//! R Markdown. The code of an `.Rmd` file is run by `knitr` in the R installed
//! on this computer, and what it produces takes the code's place in the
//! Markdown, which is then previewed like any other.
//!
//! R runs only when asked to, since its code can do anything. Results are kept
//! in memory, matched to the code that made them, so that the text around the
//! code can be edited without running it again.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use typst::foundations::Bytes;

use crate::engine::Diagnostic;
use crate::markdown;
use crate::to_markdown::{self, Markdown};

/// The folder, which exists only in memory, that plots are read from.
pub const FIGURES: &str = "__typstview_r__";

/// Whether a file is R Markdown, going by its name.
pub fn is_rmarkdown(path: Option<&Path>) -> bool {
    path.and_then(Path::extension)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rmd"))
}

/// A piece of code, and how many like it came before: two chunks with the same
/// code may produce different things.
type Key = (String, usize);

/// A chunk or an inline expression.
struct Piece {
    /// Where it is in the source.
    range: Range<usize>,
    /// What `knitr` is given to run it.
    key: Key,
    block: bool,
    /// The code inside, without fences.
    body: String,
}

#[derive(Default)]
struct Scanned {
    /// In the order R is to run them.
    pieces: Vec<Piece>,
    /// The front matter, without its `---` lines, and where it ends.
    front_matter: Option<(String, usize)>,
}

/// The code in a file: chunks such as ```` ```{r} ````, and inline `` `r x` ``.
/// Typst blocks, `{typ}`, are this app's own and are left to it.
fn scan(source: &str) -> Scanned {
    let mut found = Scanned::default();
    let piece = |range, code: String, block, body: String| Piece {
        range,
        key: (code, 0),
        block,
        body,
    };
    let mut chunk: Option<(String, Range<usize>, String)> = None;
    let mut metadata = false;
    // Where inline code is not looked for.
    let mut verbatim: Vec<Range<usize>> = Vec::new();
    for (event, range) in Parser::new_ext(source, markdown::options()).into_offset_iter() {
        match event {
            Event::Start(Tag::MetadataBlock(_)) => {
                metadata = true;
                verbatim.push(range.clone());
                found.front_matter = Some((String::new(), range.end));
            }
            Event::End(TagEnd::MetadataBlock(_)) => metadata = false,
            Event::Text(text) if metadata => {
                if let Some((yaml, _)) = found.front_matter.as_mut() {
                    yaml.push_str(&text);
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                verbatim.push(range.clone());
                let CodeBlockKind::Fenced(info) = kind else {
                    continue;
                };
                let info = info.trim();
                if info.starts_with('{')
                    && info.ends_with('}')
                    && !info.starts_with("{=")
                    && !info.starts_with("{.")
                    && markdown::language(info) != markdown::RUN_LANGUAGE
                {
                    chunk = Some((info.to_string(), range, String::new()));
                }
            }
            Event::Text(text) => {
                if let Some((_, _, body)) = chunk.as_mut() {
                    body.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((info, range, body)) = chunk.take() {
                    // Longer than any run of backticks in the code.
                    let mut fence = "```".to_string();
                    while body.contains(&fence) {
                        fence.push('`');
                    }
                    let newline = if body.ends_with('\n') || body.is_empty() {
                        ""
                    } else {
                        "\n"
                    };
                    let code = format!("{fence}{info}\n{body}{newline}{fence}");
                    found.pieces.push(piece(range, code, true, body));
                }
            }
            _ => {}
        }
    }
    for range in inline_code(source, &verbatim) {
        let text = source[range.start + 1..range.end - 1].replace('\n', " ");
        let body = text[2..].to_string();
        found
            .pieces
            .push(piece(range, format!("`{text}`"), false, body));
    }
    // R runs the file from top to bottom.
    found.pieces.sort_by_key(|p| p.range.start);
    // The count of like pieces must follow that order.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for p in &mut found.pieces {
        let count = seen.entry(p.key.0.clone()).or_insert(0);
        p.key.1 = *count;
        *count += 1;
    }
    // Code in the title, author or date, as in `date: "`r Sys.Date()`"`.
    for (_, value) in heading_fields(found.front_matter.as_ref()) {
        if let Some(expression) = inline_expression(&value) {
            let code = format!("`r {expression}`");
            let mut heading = piece(0..0, code, false, expression.to_string());
            heading.key.1 = seen.get(&heading.key.0).copied().unwrap_or(0);
            found.pieces.push(heading);
        }
    }
    found
}

/// Where each `` `r x` `` is, outside `verbatim`. It is looked for in the text
/// itself, since it runs even where Markdown sees something else, as in math.
/// Spans between backticks, as `` `` `r x` `` `` to show code, are passed over.
fn inline_code(source: &str, verbatim: &[Range<usize>]) -> Vec<Range<usize>> {
    let ticks = |at: usize| source[at..].len() - source[at..].trim_start_matches('`').len();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = source[from..].find('`').map(|i| from + i) {
        let open = ticks(at);
        from = at + open;
        if let Some(skipped) = verbatim.iter().find(|v| v.contains(&at)) {
            from = skipped.end;
            continue;
        }
        // The next run as long as this one, within the paragraph.
        let paragraph = source[from..].find("\n\n").map_or(source.len(), |i| from + i);
        let mut search = from;
        while let Some(close) = source[search..paragraph].find('`').map(|i| search + i) {
            search = close + ticks(close);
            if ticks(close) == open {
                if open == 1 && source[from..].starts_with("r ") {
                    found.push(at..search);
                }
                from = search;
                break;
            }
        }
    }
    found
}

fn inline_expression(value: &str) -> Option<&str> {
    value.trim().strip_prefix("`r ")?.strip_suffix('`')
}

/// The title, author and date that front matter gives.
fn heading_fields(front_matter: Option<&(String, usize)>) -> Vec<(&'static str, String)> {
    let Some(Ok(serde_yaml::Value::Mapping(map))) =
        front_matter.map(|(yaml, _)| serde_yaml::from_str(yaml))
    else {
        return Vec::new();
    };
    let text = |value: &serde_yaml::Value| match value {
        serde_yaml::Value::String(s) => Some(s.clone()),
        serde_yaml::Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let mut fields = Vec::new();
    for name in ["title", "author", "date"] {
        match map.get(name) {
            Some(serde_yaml::Value::Sequence(list)) => {
                fields.extend(list.iter().filter_map(text).map(|v| (name, v)));
            }
            Some(value) => fields.extend(text(value).map(|v| (name, v))),
            None => {}
        }
    }
    fields
}

/// What running a file's code gave.
#[derive(Default)]
pub struct Results {
    outputs: HashMap<Key, String>,
    /// Plots, by the path the Markdown names them with.
    pub figures: HashMap<String, Bytes>,
    /// The file name `knitr` gave each plot.
    names: HashMap<String, String>,
    /// Why the last run stopped, and the code it stopped in.
    failure: Option<Failure>,
}

#[derive(Debug)]
pub struct Failure {
    message: String,
    code: Option<String>,
}

impl Results {
    /// Whether any code has a result.
    pub fn has_outputs(&self) -> bool {
        !self.outputs.is_empty()
    }

    /// Make an exported copy's plots files in `folder`, which is beside it.
    /// Their names begin with `prefix`, the copy's own name, so that documents
    /// sharing the folder keep their plots apart.
    pub fn export_figures(&self, markdown: &mut Markdown, folder: &str, prefix: &str) {
        let plain = |name: &str| -> String {
            let kept = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
            name.chars().map(|c| if kept(c) { c } else { '-' }).collect()
        };
        let mut used: Vec<&String> = self
            .figures
            .keys()
            .filter(|stored| markdown.text.contains(*stored))
            .collect();
        used.sort();
        for stored in used {
            let original = self.names.get(stored).map_or(stored.as_str(), String::as_str);
            let mut name = plain(&format!("{prefix}-{original}"));
            let mut count = 1;
            while markdown.assets.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                count += 1;
                name = plain(&format!("{prefix}-{count}-{original}"));
            }
            let link = to_markdown::encode_url(&format!("{folder}/{name}"));
            markdown.text = markdown.text.replace(stored, &link);
            markdown
                .assets
                .push((name, self.figures[stored].to_vec()));
        }
    }

    /// Take in a new run. A failed one keeps the earlier results.
    pub fn update(&mut self, run: Result<Results, Failure>) {
        match run {
            Ok(results) => *self = results,
            Err(failure) => self.failure = Some(failure),
        }
    }
}

/// `text` without the front matter it begins with, for an exported copy: its
/// title, author and date are by then in the text.
pub fn without_front_matter(text: &str) -> &str {
    let mut parser = Parser::new_ext(text, markdown::options()).into_offset_iter();
    match parser.next() {
        Some((Event::Start(Tag::MetadataBlock(_)), range)) if range.start == 0 => {
            text[range.end..].trim_start_matches('\n')
        }
        _ => text,
    }
}

/// `text` with each run of blank lines made one, as chunks that show nothing
/// leave several. Fenced code stays as it is.
pub fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // The run of backticks or tildes that opened the block we are in.
    let mut fence: Option<String> = None;
    let mut blank = false;
    for line in text.split_inclusive('\n') {
        let start = line.trim_start_matches([' ', '>']);
        let mark = start.chars().next().filter(|c| matches!(c, '`' | '~'));
        let run: String = mark.map_or(String::new(), |m| {
            start.chars().take_while(|&c| c == m).collect()
        });
        match &fence {
            Some(open) if run.starts_with(open.as_str()) && start.trim() == run => fence = None,
            Some(_) => {}
            None if run.len() >= 3 => fence = Some(run),
            None => {}
        }
        let empty = fence.is_none() && line.trim().is_empty();
        if !(empty && blank) {
            out.push_str(line);
        }
        blank = empty;
    }
    out
}

/// The Markdown to show for a file: its text with the results of its code in
/// the code's place. Code without a result is left to show as code.
pub fn compose(source: &str, results: Option<&Results>) -> (String, Vec<Diagnostic>) {
    // Offsets must match what is scanned.
    let source = markdown::clean(source);
    let found = scan(&source);
    let output = |key: &Key| results.and_then(|r| r.outputs.get(key));
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut inline_values = HashMap::new();
    let mut not_run = 0;
    for piece in &found.pieces {
        let Some(result) = output(&piece.key) else {
            not_run += 1;
            continue;
        };
        if piece.range.is_empty() {
            inline_values.insert(piece.key.0.clone(), result.trim().to_string());
        } else if piece.block {
            // Keep the result in the list or quote the chunk was in.
            let line = source[..piece.range.start].rfind('\n').map_or(0, |i| i + 1);
            let prefix: String = source[line..piece.range.start]
                .chars()
                .map(|c| if c == '>' { '>' } else { ' ' })
                .collect();
            let body = result.trim_matches('\n');
            let text = format!("\n{body}\n").replace('\n', &format!("\n{prefix}"));
            edits.push((piece.range.clone(), text));
        } else {
            edits.push((piece.range.clone(), result.trim().to_string()));
        }
    }

    let fields = heading_fields(found.front_matter.as_ref());
    if let Some((_, end)) = &found.front_matter {
        let shown = |value: &str| match inline_expression(value) {
            Some(expression) => inline_values
                .get(&format!("`r {expression}`"))
                .cloned()
                .unwrap_or_else(|| value.to_string()),
            None => value.to_string(),
        };
        let mut heading = String::new();
        for (name, value) in &fields {
            match *name {
                "title" => heading.push_str(&format!("\n\n# {}", shown(value))),
                _ => heading.push_str(&format!("\n\n{}", shown(value))),
            }
        }
        if !heading.is_empty() {
            heading.push_str("\n\n");
            edits.push((*end..*end, heading));
        }
    }

    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut composed = source.clone();
    for (range, text) in edits.into_iter().rev() {
        composed.replace_range(range, &text);
    }

    let mut diagnostics = Vec::new();
    let failure = results.and_then(|r| r.failure.as_ref());
    if let Some(failure) = failure {
        let mut error = Diagnostic::warning(format!("R: {}", failure.message));
        error.severity = "error";
        // Point at the chunk, if it is still there.
        let at = failure.code.as_deref().and_then(|code| {
            found
                .pieces
                .iter()
                .find(|p| !p.range.is_empty() && p.body.trim_end() == code.trim_end())
        });
        if let Some(piece) = at {
            let before = &source[..piece.range.start];
            let line_start = before.rfind('\n').map_or(0, |i| i + 1);
            let from = before.encode_utf16().count();
            let length = source[piece.range.clone()]
                .lines()
                .next()
                .unwrap_or_default()
                .encode_utf16()
                .count();
            error.line = Some(before.matches('\n').count() + 1);
            error.column = Some(before[line_start..].chars().count() + 1);
            error.from = Some(from);
            error.to = Some(from + length);
        }
        diagnostics.push(error);
    }
    if not_run > 0 {
        let message = if results.is_none_or(|r| r.outputs.is_empty()) {
            "R code has not been run, so it is shown as code. Press Run R.".to_string()
        } else {
            format!(
                "{not_run} piece{} of R code changed since the last run. Press Run R; other \
                 results may be out of date too.",
                if not_run == 1 { "" } else { "s" }
            )
        };
        diagnostics.push(Diagnostic::warning(message));
    }
    (composed, diagnostics)
}

// ------------------------------------------------------------------ Running R

/// The script that runs the code. Its arguments are the file to knit, the file
/// to write, the folder for temporary files and the folder to run in.
const SCRIPT: &str = r#"
args <- commandArgs(trailingOnly = TRUE)
fail <- function(message, status) {
  writeLines(enc2utf8(message), file.path(args[3], "error.txt"), useBytes = TRUE)
  quit(save = "no", status = status)
}
if (!requireNamespace("knitr", quietly = TRUE)) {
  fail('the R package "knitr" is not installed. In R, run install.packages("knitr").', 3)
}
knitr::render_markdown()
default_plot <- knitr::knit_hooks$get("plot")
knitr::knit_hooks$set(
  plot = function(x, options) {
    out <- default_plot(x, options)
    caption <- options$fig.cap
    if (length(caption) && nzchar(caption[1])) out <- paste0(out, "\n\n*", caption[1], "*\n\n")
    out
  },
  typstview = function(before, options, envir) {
    if (before) writeLines(enc2utf8(options$code), file.path(args[3], "chunk.txt"), useBytes = TRUE)
    NULL
  }
)
knitr::opts_chunk$set(
  typstview = TRUE, error = FALSE, fig.path = "figure/", dev = "png", dpi = 192,
  fig.width = 7, fig.height = 5
)
knitr::opts_knit$set(root.dir = args[4], base.dir = paste0(args[3], "/"))
envir <- new.env(parent = globalenv())
tryCatch({
  params <- knitr::knit_params(readLines(file.path(args[3], "front.Rmd"), encoding = "UTF-8"))
  if (length(params)) {
    assign("params", setNames(lapply(params, `[[`, "value"), vapply(params, `[[`, "", "name")), envir)
  }
  knitr::knit(args[1], args[2], quiet = TRUE, envir = envir, encoding = "UTF-8")
}, error = function(e) fail(conditionMessage(e), 1))
"#;

fn marker(index: usize) -> (String, String) {
    (
        format!("<!--typstview:{index}-->"),
        format!("<!--typstview:/{index}-->"),
    )
}

/// Where `Rscript` is. A program started from the desktop, as on macOS, may not
/// have the `PATH` of a terminal, so the usual places are looked in too.
fn find_rscript() -> Option<PathBuf> {
    if let Some(chosen) = std::env::var_os("TYPSTVIEW_RSCRIPT") {
        return Some(chosen.into());
    }
    let name = if cfg!(windows) {
        "Rscript.exe"
    } else {
        "Rscript"
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if cfg!(windows) {
        let programs = std::env::var_os("ProgramFiles").unwrap_or_default();
        let mut versions: Vec<PathBuf> = fs::read_dir(Path::new(&programs).join("R"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("bin"))
            .collect();
        versions.sort();
        folders.extend(versions.into_iter().rev());
    } else {
        folders.extend(
            [
                "/usr/local/bin",
                "/opt/homebrew/bin",
                "/Library/Frameworks/R.framework/Resources/bin",
                "/usr/bin",
            ]
            .map(PathBuf::from),
        );
    }
    folders
        .into_iter()
        .map(|folder| folder.join(name))
        .find(|p| p.is_file())
}

/// The R process now running, so that it can be stopped.
#[derive(Clone, Default)]
pub struct Running(Arc<Mutex<Slot>>);

#[derive(Default)]
struct Slot {
    busy: bool,
    stopped: bool,
    child: Option<Child>,
}

impl Running {
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn stop(&self) {
        let mut slot = self.slot();
        slot.stopped = slot.busy;
        if let Some(child) = slot.child.as_mut() {
            let _ = child.kill();
        }
    }
}

/// A folder for one run, removed afterwards.
struct Work(PathBuf);

impl Work {
    fn new() -> Result<Self, String> {
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "typstview-r-{}-{run}-{time}",
            std::process::id()
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&path)
            .map_err(|e| format!("could not make a temporary folder: {e}"))?;
        Ok(Self(path))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// How a run ended, when R could be run at all.
pub enum Ran {
    Finished(Result<Results, Failure>),
    Stopped,
}

/// Run the code of `source`, the text of the file at `path`, in its folder.
pub fn run(path: &Path, source: &str, running: &Running) -> Result<Ran, String> {
    let rscript = find_rscript().ok_or(
        "R was not found. Install it from https://cran.r-project.org, or set \
         TYPSTVIEW_RSCRIPT to the path of Rscript.",
    )?;
    {
        let mut slot = running.slot();
        if slot.busy {
            return Err("R is already running".into());
        }
        slot.busy = true;
        slot.stopped = false;
    }
    let result = run_with(&rscript, path, source, running);
    let mut slot = running.slot();
    slot.busy = false;
    slot.child = None;
    result
}

fn run_with(
    rscript: &Path,
    path: &Path,
    source: &str,
    running: &Running,
) -> Result<Ran, String> {
    let found = scan(&markdown::clean(source));
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let work = Work::new()?;
    let file = |name: &str| work.0.join(name);
    let write = |name: &str, text: &str| {
        fs::write(file(name), text).map_err(|e| format!("could not write for R: {e}"))
    };

    let mut input = String::new();
    for (index, piece) in found.pieces.iter().enumerate() {
        let (open, close) = marker(index);
        let code = &piece.key.0;
        if piece.block {
            input.push_str(&format!("{open}\n\n{code}\n\n{close}\n\n"));
        } else {
            input.push_str(&format!("{open}{code}{close}\n\n"));
        }
    }
    write("in.Rmd", &input)?;
    let yaml = found.front_matter.map(|(yaml, _)| yaml).unwrap_or_default();
    write("front.Rmd", &format!("---\n{yaml}---\n"))?;
    write("run.R", SCRIPT)?;
    let log = fs::File::create(file("log.txt")).map_err(|e| e.to_string())?;

    let mut command = Command::new(rscript);
    command
        .arg(file("run.R"))
        .args([file("in.Rmd"), file("out.md"), work.0.clone()])
        .arg(folder)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));
    // Without a locale, R cannot handle text beyond ASCII.
    let unset = |name: &str| std::env::var_os(name).is_none_or(|v| v == OsStr::new(""));
    if cfg!(unix) && ["LANG", "LC_ALL", "LC_CTYPE"].iter().all(|n| unset(n)) {
        let locale = if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        };
        command.env("LC_CTYPE", locale);
    }
    #[cfg(windows)]
    {
        // No console window.
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    }
    let child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", rscript.display()))?;
    {
        let mut slot = running.slot();
        slot.child = Some(child);
        // Asked to stop while it was starting.
        if slot.stopped {
            drop(slot);
            running.stop();
        }
    }
    let status = loop {
        let mut slot = running.slot();
        let child = slot.child.as_mut().ok_or("R was lost")?;
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(50));
    };
    if running.slot().stopped {
        return Ok(Ran::Stopped);
    }

    let read = |name: &str| fs::read_to_string(file(name)).ok();
    if !status.success() {
        let message = read("error.txt").unwrap_or_else(|| {
            let log = read("log.txt").unwrap_or_default();
            let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
            lines[lines.len().saturating_sub(6)..].join("\n")
        });
        let message = message.trim().to_string();
        // Trouble with the installation, not with the document.
        if status.code() == Some(3) {
            return Err(message);
        }
        return Ok(Ran::Finished(Err(Failure {
            message,
            code: read("chunk.txt"),
        })));
    }

    let knitted = read("out.md").ok_or("R wrote no result")?;
    let (figures, names) = read_figures(&work.0)?;
    let original = names
        .iter()
        .filter(|(written, _)| !written.contains("%20"))
        .map(|(written, stored)| (stored.clone(), written["figure/".len()..].to_string()))
        .collect();
    let mut outputs = HashMap::new();
    for (index, piece) in found.pieces.into_iter().enumerate() {
        let (open, close) = marker(index);
        let produced = knitted
            .split_once(&open)
            .and_then(|(_, rest)| rest.split_once(&close));
        // A chunk can end the run early, as `knitr::knit_exit()` does.
        let Some((output, _)) = produced else {
            continue;
        };
        let mut output = output.to_string();
        for (written, stored) in &names {
            output = output.replace(written, stored);
        }
        outputs.insert(piece.key, output);
    }
    Ok(Ran::Finished(Ok(Results {
        outputs,
        figures,
        names: original,
        failure: None,
    })))
}

type Figures = (HashMap<String, Bytes>, Vec<(String, String)>);

/// The plots made, and how each is named in the output and from now on.
fn read_figures(work: &Path) -> Result<Figures, String> {
    static BATCHES: AtomicUsize = AtomicUsize::new(0);
    let batch = BATCHES.fetch_add(1, Ordering::Relaxed);
    let mut figures = HashMap::new();
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir(work.join("figure")) else {
        return Ok((figures, names));
    };
    for (index, entry) in entries.flatten().enumerate() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let extension = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        let data = fs::read(entry.path()).map_err(|e| format!("could not read a plot: {e}"))?;
        // A name of our own has nothing that Markdown would trip on.
        let stored = format!("{FIGURES}/{batch}-{index}.{extension}");
        figures.insert(stored.clone(), Bytes::new(data));
        let written = format!("figure/{name}");
        if written.contains(' ') {
            names.push((written.replace(' ', "%20"), stored.clone()));
        }
        names.push((written, stored));
    }
    // Longer names first, so that none is replaced within another.
    names.sort_by_key(|(written, _)| std::cmp::Reverse(written.len()));
    Ok((figures, names))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    const SOURCE: &str = "---\ntitle: Report\ndate: \"`r 2000 + 26`\"\n---\n\n\
        ```{r setup, include=FALSE}\nx <- c(2, 4, 9)\n```\n\n\
        The mean is `r mean(x)`.\n\n\
        - item\n\n  ```{r}\n  sum(x)\n  ```\n\n\
        ```{r, fig.cap=\"A plot\"}\nplot(x)\n```\n\n\
        ```{typ}\n#[typst]\n```\n\n\
        Math: $a = `r mtcars$wt[1]`$, shown: `` `r no` ``.\n";

    fn results() -> Results {
        let mut outputs = HashMap::new();
        for piece in scan(SOURCE).pieces {
            let output = match piece.body.trim() {
                "mean(x)" => "5",
                "mtcars$wt[1]" => "2.62",
                "sum(x)" => "\n```\n## [1] 15\n```\n",
                "2000 + 26" => "2026",
                _ => "",
            };
            outputs.insert(piece.key, output.to_string());
        }
        Results {
            outputs,
            ..Results::default()
        }
    }

    #[test]
    fn finds_chunks_and_inline_code_but_not_typst() {
        let bodies: Vec<String> = scan(SOURCE)
            .pieces
            .into_iter()
            .map(|p| p.body.trim().to_string())
            .collect();
        assert_eq!(
            bodies,
            [
                "x <- c(2, 4, 9)",
                "mean(x)",
                "sum(x)",
                "plot(x)",
                "mtcars$wt[1]",
                "2000 + 26"
            ]
        );
    }

    #[test]
    fn puts_results_in_place_of_code() {
        let (composed, diagnostics) = compose(SOURCE, Some(&results()));
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(composed.contains("The mean is 5."), "{composed}");
        assert!(composed.contains("# Report\n\n2026"), "{composed}");
        assert!(composed.contains("  ## [1] 15"), "{composed}");
        assert!(!composed.contains("x <- c"), "{composed}");
        assert!(composed.contains("```{typ}"), "{composed}");
        assert!(composed.contains("$a = 2.62$"), "{composed}");
        assert!(composed.contains("`` `r no` ``"), "{composed}");
    }

    #[test]
    fn shows_code_not_run_and_says_so() {
        let (composed, diagnostics) = compose(SOURCE, None);
        assert!(composed.contains("x <- c") && composed.contains("`r mean(x)`"));
        assert!(diagnostics[0].message.contains("has not been run"));

        let edited = SOURCE.replace("sum(x)", "max(x)");
        let (composed, diagnostics) = compose(&edited, Some(&results()));
        assert!(composed.contains("max(x)") && composed.contains("The mean is 5."));
        assert!(diagnostics[0].message.starts_with("1 piece"));
    }

    #[test]
    fn tidies_blank_lines_outside_code() {
        let text = "a\n\n\n\nb\n\n```\n1\n\n\n2\n```\n\n\nc\n";
        assert_eq!(tidy(text), "a\n\nb\n\n```\n1\n\n\n2\n```\n\nc\n");
    }

    #[test]
    fn points_at_the_chunk_that_failed() {
        let mut results = Results::default();
        results.update(Err(Failure {
            message: "boom".into(),
            code: Some("sum(x)\n".into()),
        }));
        let (_, diagnostics) = compose(SOURCE, Some(&results));
        assert_eq!(diagnostics[0].severity, "error");
        assert_eq!(diagnostics[0].line, Some(14));
    }

    /// Needs R with knitr: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn runs_r() {
        let folder = std::env::temp_dir().join(format!("typstview-rmd-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("data.csv"), "a\n1\n2\n").unwrap();
        let path = folder.join("report.Rmd");
        let source = format!(
            "{SOURCE}\n```{{r my plot}}\nplot(1:3)\n```\n\n\
             Rows: `r nrow(read.csv(\"data.csv\"))`, naïve: `r \"é\"`.\n"
        );
        let running = Running::default();
        let Ok(Ran::Finished(Ok(results))) = run(&path, &source, &running) else {
            panic!("R did not finish");
        };
        assert_eq!(results.figures.len(), 2);
        let (composed, diagnostics) = compose(&source, Some(&results));
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        for expected in ["The mean is 5.", "Rows: 2, naïve: é.", "*A plot*", FIGURES] {
            assert!(composed.contains(expected), "{expected}: {composed}");
        }
        assert!(!composed.contains("](figure/"), "{composed}");

        let mut engine = Engine::new();
        engine.store_r(&path, Ok(results));
        let output = engine.compile(Some(&path), source.clone(), &[]);
        assert!(output.pages.is_some(), "{:?}", output.diagnostics);
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);

        let target = folder.join("report.md");
        let images = crate::export::assets_folder(Some(&path), &target);
        let (markdown, warnings) = engine
            .github_markdown(Some(&path), &source, &images, "report")
            .unwrap();
        let warnings = crate::export::markdown_warnings(warnings, &markdown.notes);
        assert!(warnings.is_empty(), "{warnings:?}");
        let text = &markdown.text;
        assert!(text.starts_with("# Report"), "{text}");
        assert!(text.contains("](images/report-unnamed-chunk-"), "{text}");
        assert!(text.contains("](images/report-my-plot-1.png"), "{text}");
        assert!(!text.contains(FIGURES), "{text}");
        crate::export::write_markdown(Some(&path), &target, &markdown, false, warnings).unwrap();
        assert_eq!(markdown.assets.len(), 2);
        for (name, _) in &markdown.assets {
            assert!(folder.join("images").join(name).is_file(), "{name}");
        }

        let bad = source.replace("sum(x)", "stop('boom')");
        let Ok(Ran::Finished(Err(failure))) = run(&path, &bad, &running) else {
            panic!("the error was not reported");
        };
        assert!(failure.message.contains("boom"), "{}", failure.message);
        assert!(failure.code.unwrap().contains("boom"));

        let slow = "```{r}\nSys.sleep(60)\n```\n";
        let stopper = running.clone();
        let stop = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            stopper.stop();
        });
        let started = std::time::Instant::now();
        assert!(matches!(run(&path, slow, &running), Ok(Ran::Stopped)));
        assert!(started.elapsed() < Duration::from_secs(30));
        stop.join().unwrap();
        fs::remove_dir_all(folder).unwrap();
    }
}
