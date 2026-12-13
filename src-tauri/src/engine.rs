//! The embedded Typst compiler.
//!
//! The document being edited is served from memory, so the preview always shows
//! the editor buffer, saved or not. Every other file (includes, images, data,
//! bibliographies) is read from the folder that contains the document.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::front_matter;
use crate::github;
use crate::latex;
use crate::markdown::{self, Dialect, Equation};
use crate::rmarkdown;
use crate::to_markdown::{self, Markdown};
use serde::Serialize;
use typst::diag::{FileError, FileResult, Severity, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration, Output};
use typst::syntax::{
    highlight, DiagSpan, FileId, LinkedNode, RootedPath, Source, VirtualPath, VirtualRoot,
};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Feature, Library, LibraryExt, World, WorldExt};
use typst_kit::datetime::Time;
use typst_kit::downloader::SystemDownloader;
use typst_kit::files::{FileLoader, FileStore, FsRoot};
use typst_kit::fonts::{FontSource, FontStore};
use typst_kit::packages::SystemPackages;
use typst_layout::PagedDocument;

/// A font from the system. The faces of one file share its bytes, and the file
/// is mapped rather than read, so that a large collection costs little memory
/// (several faces of a CJK collection otherwise each hold a full copy).
struct SystemFont {
    path: PathBuf,
    index: u32,
    files: Arc<Mutex<HashMap<PathBuf, Bytes>>>,
}

impl FontSource for SystemFont {
    fn load(&self) -> Option<Font> {
        let mut files = self.files.lock().ok()?;
        let data = match files.get(&self.path) {
            Some(data) => data.clone(),
            None => {
                let file = std::fs::File::open(&self.path).ok()?;
                // SAFETY: as in Typst's own command line, a font file is
                // assumed not to be changed while the app runs.
                let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
                let data = Bytes::new(map);
                files.insert(self.path.clone(), data.clone());
                data
            }
        };
        Font::new(data, self.index)
    }
}

/// File name used for a document that has never been saved.
const UNTITLED: &str = "untitled.typ";

/// Resolves file requests from the compiler.
struct Loader {
    /// Folder of the open document. `None` while the document is untitled.
    root: Option<PathBuf>,
    /// The open document's id and current editor text.
    main: FileId,
    text: String,
    packages: SystemPackages,
    /// Set while compiling a Markdown file. Its equations may run code, which
    /// must not bring in other packages or reach files besides local images.
    restricted: bool,
    /// Plots made by the R code of an R Markdown file, which are not on disk.
    figures: HashMap<String, Bytes>,
}

/// What a Markdown file's compile may load besides itself.
fn allowed_for_markdown(id: FileId) -> bool {
    match id.root() {
        VirtualRoot::Package(spec) => {
            let (name, version) = markdown::MATH_PACKAGE;
            spec.namespace == "preview"
                && spec.name == name
                && spec.version.to_string() == version
        }
        VirtualRoot::Project => {
            let path = id.vpath().get_without_slash();
            let extension = path.rsplit('.').next().unwrap_or_default();
            ["png", "jpg", "jpeg", "gif", "svg", "webp", "pdf"]
                .iter()
                .any(|image| extension.eq_ignore_ascii_case(image))
        }
    }
}

impl FileLoader for Loader {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main {
            return Ok(Bytes::from_string(self.text.clone()));
        }
        if self.restricted && !allowed_for_markdown(id) {
            return Err(FileError::AccessDenied);
        }
        if let Some(figure) = self.figures.get(id.vpath().get_without_slash()) {
            return Ok(figure.clone());
        }
        match id.root() {
            VirtualRoot::Project => match &self.root {
                Some(root) => FsRoot::new(root.clone()).load(id.vpath()),
                None => Err(FileError::Other(Some(
                    "save the document first to use files next to it".into(),
                ))),
            },
            VirtualRoot::Package(spec) => self.packages.obtain(spec)?.load(id.vpath()),
        }
    }
}

pub struct Engine {
    library: LazyHash<Library>,
    /// Used instead of `library` while exporting HTML; built on first use.
    html_library: Option<LazyHash<Library>>,
    fonts: FontStore,
    files: FileStore<Loader>,
    time: Time,
    /// The last successful compile of the open document. Autocomplete and
    /// hover use it to know about labels and the values of variables.
    last: Option<(Option<PathBuf>, PagedDocument)>,
    /// Whether the math package can typeset each equation tried by itself, or
    /// why not.
    equations: HashMap<Tried, Result<(), String>>,
    /// The same for each set rule from a Markdown file's front matter.
    settings: HashMap<String, Result<(), String>>,
    /// When the math package could not be loaded, and why.
    math_failed: Option<(Instant, String)>,
    /// What the last run of each R Markdown file's code gave.
    r_results: HashMap<PathBuf, rmarkdown::Results>,
}

/// An equation's text, whether it is on its own line, and a syntax.
type Tried = (String, bool, Dialect);

/// How long to go without the math package before trying to get it again, so
/// that being offline does not slow every keystroke.
const MATH_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

impl World for Engine {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }
    fn main(&self) -> FileId {
        self.files.loader().main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

/// Whether a file is Markdown, going by its name.
pub fn is_markdown(path: Option<&Path>) -> bool {
    path.and_then(Path::extension).is_some_and(|extension| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    }) || rmarkdown::is_rmarkdown(path)
}

/// One compile error or warning, ready for display.
#[derive(Debug, Clone, Serialize)]
pub struct Diagnostic {
    pub severity: &'static str,
    pub message: String,
    pub hints: Vec<String>,
    /// File the diagnostic points into; `None` for the open document.
    pub file: Option<String>,
    /// 1-based position, when the diagnostic points at source code.
    pub line: Option<usize>,
    pub column: Option<usize>,
    /// UTF-16 offsets (what the editor uses); only set for the open document.
    pub from: Option<usize>,
    pub to: Option<usize>,
}

impl Diagnostic {
    /// A warning that does not point at any source.
    pub(crate) fn warning(message: String) -> Self {
        Self {
            severity: "warning",
            message,
            hints: Vec::new(),
            file: None,
            line: None,
            column: None,
            from: None,
            to: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PageOutput {
    pub hash: String,
    /// Omitted when the caller already holds a page with this hash.
    pub svg: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CompileOutput {
    /// `None` when compilation failed; the caller keeps its last good preview.
    pub pages: Option<Vec<PageOutput>>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut fonts = FontStore::new();
        // System fonts first, so they win over the bundled copies (as in the CLI).
        let files = Arc::new(Mutex::new(HashMap::new()));
        fonts.extend(typst_kit::fonts::system().map(|(font, info)| {
            let path = font.path;
            (SystemFont { path, index: font.index, files: files.clone() }, info)
        }));
        fonts.extend(typst_kit::fonts::embedded());

        let packages = SystemPackages::new(SystemDownloader::new(concat!(
            "typstview/",
            env!("CARGO_PKG_VERSION")
        )));
        let loader = Loader {
            root: None,
            main: file_id(UNTITLED),
            text: String::new(),
            packages,
            restricted: false,
            figures: HashMap::new(),
        };

        Self {
            library: LazyHash::new(Library::default()),
            html_library: None,
            fonts,
            files: FileStore::new(loader),
            time: Time::system(),
            last: None,
            equations: HashMap::new(),
            settings: HashMap::new(),
            math_failed: None,
            r_results: HashMap::new(),
        }
    }

    /// Point the compiler at the current editor contents.
    pub(crate) fn set_document(&mut self, path: Option<&Path>, text: String) {
        let (root, name) = match path {
            Some(p) => (
                p.parent().map(Path::to_path_buf),
                p.file_name().map(|n| n.to_string_lossy().into_owned()),
            ),
            None => (None, None),
        };
        let loader = self.files.loader_mut();
        loader.main = file_id(name.as_deref().unwrap_or(UNTITLED));
        loader.root = root;
        loader.text = text;
        loader.restricted = false;
        // Re-read everything on next access so edits to included files show up.
        self.files.reset();
        self.time.reset();
    }

    fn run<D: Output>(&self) -> (Option<D>, Vec<Diagnostic>) {
        let result = typst::compile::<D>(self);
        let mut diagnostics = Vec::new();
        let document = match result.output {
            Ok(document) => Some(document),
            Err(errors) => {
                diagnostics.extend(errors.iter().map(|d| self.convert(d)));
                None
            }
        };
        diagnostics.extend(result.warnings.iter().map(|d| self.convert(d)));
        // Bound the incremental compilation cache.
        comemo::evict(10);
        (document, diagnostics)
    }

    /// Compile to one SVG per page. Pages whose hash is in `known` at the same
    /// position are returned without their SVG.
    pub fn compile(
        &mut self,
        path: Option<&Path>,
        text: String,
        known: &[String],
    ) -> CompileOutput {
        let (document, diagnostics) = self.compile_paged(path, text);
        let pages =document.as_ref().map(|document| {
            let options = typst_svg::SvgOptions::default();
            document
                .pages()
                .iter()
                .enumerate()
                .map(|(i, page)| {
                    let svg = typst_svg::svg(page, &options);
                    let mut hasher = DefaultHasher::new();
                    svg.hash(&mut hasher);
                    let hash = format!("{:016x}", hasher.finish());
                    let unchanged = known.get(i) == Some(&hash);
                    PageOutput {
                        hash,
                        svg: (!unchanged).then_some(svg),
                    }
                })
                .collect()
        });
        if let Some(document) = document {
            self.last = Some((path.map(Path::to_path_buf), document));
        }
        CompileOutput { pages, diagnostics }
    }

    /// The paged form of the document, or the errors that prevented it.
    pub(crate) fn paged(
        &mut self,
        path: Option<&Path>,
        text: String,
    ) -> Result<PagedDocument, Vec<Diagnostic>> {
        let (document, diagnostics) = self.compile_paged(path, text);
        document.ok_or(diagnostics)
    }

    /// Keep what running an R Markdown file's code gave.
    pub(crate) fn store_r(
        &mut self,
        path: &Path,
        run: Result<rmarkdown::Results, rmarkdown::Failure>,
    ) {
        self.r_results.entry(path.to_path_buf()).or_default().update(run);
    }

    /// Lay out the open file: Typst as it is, and Markdown converted to Typst.
    fn compile_paged(
        &mut self,
        path: Option<&Path>,
        text: String,
    ) -> (Option<PagedDocument>, Vec<Diagnostic>) {
        if !is_markdown(path) {
            self.set_document(path, text);
            return self.run();
        }
        let results = path.and_then(|p| self.r_results.get(p));
        let (text, from_r) = if rmarkdown::is_rmarkdown(path) {
            rmarkdown::compose(&text, results)
        } else {
            (text, Vec::new())
        };
        let figures = results.map(|r| r.figures.clone()).unwrap_or_default();
        self.files.loader_mut().figures = figures;
        let (document, mut diagnostics) = self.compile_markdown(path, &text);
        // Positions would refer to the converted text, which nobody sees.
        for d in &mut diagnostics {
            if d.file.is_none() {
                (d.line, d.column, d.from, d.to) = (None, None, None, None);
            }
        }
        // These point into the file as written, and come first.
        diagnostics.splice(0..0, from_r);
        (document, diagnostics)
    }

    /// A Markdown file with the settings its front matter asks for.
    fn compile_markdown(
        &mut self,
        path: Option<&Path>,
        text: &str,
    ) -> (Option<PagedDocument>, Vec<Diagnostic>) {
        let (settings, mut problems) = self.usable_settings(path, text);
        let (document, mut diagnostics) = self.compile_converted(path, text, &settings);
        diagnostics.append(&mut problems);
        (document, diagnostics)
    }

    /// The file's set rules that work, and a warning for each that does not, so
    /// that one mistake cannot take away the preview.
    pub(crate) fn usable_settings(
        &mut self,
        path: Option<&Path>,
        text: &str,
    ) -> (String, Vec<Diagnostic>) {
        let found = front_matter::read(text);
        let mut rules = String::new();
        let mut problems = found.problems;
        for setting in found.settings {
            let outcome = match self.settings.get(&setting.rule) {
                Some(known) => known.clone(),
                None => {
                    // Content makes Typst lay the page out.
                    self.set_markdown(path, format!("{}\nx\n", setting.rule));
                    let outcome = match self.run::<PagedDocument>() {
                        (Some(_), _) => Ok(()),
                        (None, diagnostics) => Err(diagnostics
                            .first()
                            .map(|d| d.message.clone())
                            .unwrap_or_default()),
                    };
                    if self.settings.len() >= 500 {
                        self.settings.clear();
                    }
                    self.settings.insert(setting.rule.clone(), outcome.clone());
                    outcome
                }
            };
            match outcome {
                Ok(()) => {
                    rules.push_str(&setting.rule);
                    rules.push('\n');
                }
                Err(why) => problems.push(format!("`{}` ignored: {why}", setting.name)),
            }
        }
        if !rules.is_empty() {
            rules.push('\n');
        }
        let warnings = problems
            .into_iter()
            .map(|p| Diagnostic::warning(format!("Front matter: {p}")))
            .collect();
        (rules, warnings)
    }

    /// Typeset every equation if possible. If not, show the ones at fault as
    /// written and say so, so that one equation cannot take away the preview.
    fn compile_converted(
        &mut self,
        path: Option<&Path>,
        text: &str,
        settings: &str,
    ) -> (Option<PagedDocument>, Vec<Diagnostic>) {
        let failed = self
            .math_failed
            .as_ref()
            .filter(|(when, _)| when.elapsed() < MATH_RETRY)
            .map(|(_, why)| why.clone());
        if let Some(why) = failed {
            return self.compile_without_package(path, text, settings, &why);
        }
        // First hope for the best: each equation in its likeliest syntax.
        let document = markdown::to_document(text, settings, &|e| e.choices.first().copied());
        self.set_markdown(path, document.source);
        let result = self.run::<PagedDocument>();
        if result.0.is_some() || document.typeset.is_empty() {
            return result;
        }

        // Something failed. Is it the math package, an equation, or neither?
        if document.typeset.iter().any(|(_, d)| *d == Dialect::Latex) {
            let probe = ("x".to_string(), false, Dialect::Latex);
            if let Err(why) = self.try_equation(path, &probe) {
                self.math_failed = Some((Instant::now(), why.clone()));
                return self.compile_without_package(path, text, settings, &why);
            }
        }
        // Try each equation by itself, in each syntax it may be in.
        let mut chosen = HashMap::new();
        let mut bad: Vec<(Equation, String)> = Vec::new();
        for (equation, _) in document.typeset {
            if chosen.contains_key(&equation) {
                continue;
            }
            let mut first_problem = None;
            let mut works = None;
            for &dialect in equation.choices {
                match self.equation_outcome(path, &equation, dialect) {
                    Ok(()) => {
                        works = Some(dialect);
                        break;
                    }
                    Err(why) => {
                        let name = match dialect {
                            Dialect::Latex => "LaTeX",
                            Dialect::Typst => "Typst",
                        };
                        first_problem.get_or_insert(format!("as {name}: {why}"));
                    }
                }
            }
            if works.is_none() {
                bad.push((equation.clone(), first_problem.unwrap_or_default()));
            }
            chosen.insert(equation, works);
        }
        let document =
            markdown::to_document(text, settings, &|e| chosen.get(e).copied().flatten());
        self.set_markdown(path, document.source);
        let (document, mut diagnostics) = self.run();
        for (equation, why) in &bad {
            let latex = equation.text.trim();
            let mut shown: String = latex.chars().take(60).collect();
            if shown.len() < latex.len() {
                shown.push('\u{2026}');
            }
            diagnostics.push(Diagnostic::warning(format!(
                "Equation shown as written, because it could not be typeset: {shown} ({why})"
            )));
        }
        (document, diagnostics)
    }

    /// With mitex out of reach, equations that may be Typst still show.
    fn compile_without_package(
        &mut self,
        path: Option<&Path>,
        text: &str,
        settings: &str,
        why: &str,
    ) -> (Option<PagedDocument>, Vec<Diagnostic>) {
        let usable = |equation: &Equation, engine: &mut Self| {
            equation.choices.contains(&Dialect::Typst)
                && engine.equation_outcome(path, equation, Dialect::Typst).is_ok()
        };
        let all = markdown::to_document(text, settings, &|e| e.choices.first().copied()).typeset;
        let mut typst = HashSet::new();
        let mut missing = false;
        for (equation, _) in all {
            if usable(&equation, self) {
                typst.insert(equation);
            } else {
                missing |= equation.choices.contains(&Dialect::Latex);
            }
        }
        let document = markdown::to_document(text, settings, &|e| {
            typst.contains(e).then_some(Dialect::Typst)
        });
        self.set_markdown(path, document.source);
        let (document, mut diagnostics) = self.run();
        if missing {
            diagnostics.push(Diagnostic::warning(format!(
                "LaTeX equations are shown as written, because the math package is not \
                 available. It is downloaded the first time, which needs a connection. ({why})"
            )));
        }
        (document, diagnostics)
    }

    /// Whether an equation can be typeset in a syntax, remembered.
    fn equation_outcome(
        &mut self,
        path: Option<&Path>,
        equation: &Equation,
        dialect: Dialect,
    ) -> Result<(), String> {
        let key = (equation.text.clone(), equation.block, dialect);
        if let Some(known) = self.equations.get(&key) {
            return known.clone();
        }
        let outcome = self.try_equation(path, &key);
        // Typing makes many unfinished equations; keep it bounded.
        if self.equations.len() >= 2000 {
            self.equations.clear();
        }
        self.equations.insert(key, outcome.clone());
        outcome
    }

    fn try_equation(
        &mut self,
        path: Option<&Path>,
        (text, block, dialect): &Tried,
    ) -> Result<(), String> {
        let import = match dialect {
            Dialect::Latex => markdown::math_import(),
            Dialect::Typst => String::new(),
        };
        let call = markdown::math_call(text, *block, *dialect);
        self.set_markdown(path, format!("{import}{call}\n"));
        match self.run::<PagedDocument>() {
            (Some(_), _) => Ok(()),
            (None, diagnostics) => Err(diagnostics
                .first()
                .map(|d| d.message.clone())
                .unwrap_or_default()),
        }
    }

    /// Like `set_document`, for what was converted from a Markdown file.
    fn set_markdown(&mut self, path: Option<&Path>, source: String) {
        self.set_document(path, source);
        self.files.loader_mut().restricted = true;
    }

    #[cfg(test)]
    pub(crate) fn set_markdown_for_test(&mut self, path: Option<&Path>, source: String) {
        self.set_markdown(path, source);
    }

    /// Whether compiling what was last set fails with an error saying `why`.
    #[cfg(test)]
    pub(crate) fn compile_current_fails(&mut self, why: &str) -> bool {
        let (document, diagnostics) = self.run::<PagedDocument>();
        document.is_none() && diagnostics.iter().any(|d| d.message.contains(why))
    }

    /// Compile to PDF bytes, or return the errors that prevented it.
    pub fn pdf(&mut self, path: Option<&Path>, text: String) -> Result<Vec<u8>, Vec<Diagnostic>> {
        let document = self.paged(path, text)?;
        typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
            .map_err(|errors| errors.iter().map(|d| self.convert(d)).collect())
    }

    /// Compile to a single HTML page. Returns it with any warnings, or the
    /// errors that prevented it. Typst's HTML export is still experimental, so
    /// the feature is switched on only here.
    pub fn html(
        &mut self,
        path: Option<&Path>,
        text: String,
    ) -> Result<(String, Vec<Diagnostic>), Vec<Diagnostic>> {
        let (document, mut diagnostics) = self.html_document(path, text)?;
        let options = typst_html::HtmlOptions { pretty: true };
        match typst_html::html(&document, &options) {
            Ok(html) => Ok((html, diagnostics)),
            Err(errors) => {
                diagnostics.extend(errors.iter().map(|d| self.convert(d)));
                Err(diagnostics)
            }
        }
    }

    /// The document as Markdown, with any warnings.
    pub fn markdown(
        &mut self,
        path: Option<&Path>,
        text: String,
        assets_folder: &str,
    ) -> Result<(Markdown, Vec<Diagnostic>), Vec<Diagnostic>> {
        let (document, warnings) = self.html_document(path, text)?;
        Ok((to_markdown::convert(&document, assets_folder), warnings))
    }

    /// The document as a tree of HTML elements, with any warnings.
    pub(crate) fn html_document(
        &mut self,
        path: Option<&Path>,
        text: String,
    ) -> Result<(typst_html::HtmlDocument, Vec<Diagnostic>), Vec<Diagnostic>> {
        if is_markdown(path) {
            let mut refused = Diagnostic::warning(
                "HTML and Markdown export are not available for Markdown files".into(),
            );
            refused.severity = "error";
            return Err(vec![refused]);
        }
        self.set_document(path, text);
        self.run_html()
    }

    /// A Markdown file with its Typst evaluated, as GitHub-flavored Markdown.
    pub fn github_markdown(
        &mut self,
        path: Option<&Path>,
        text: &str,
        assets_folder: &str,
        name: &str,
    ) -> Result<(Markdown, Vec<Diagnostic>), Vec<Diagnostic>> {
        if !rmarkdown::is_rmarkdown(path) {
            self.files.loader_mut().figures.clear();
            return github::export(self, path, text, assets_folder);
        }
        // R is not run here: the copy has what the preview shows.
        let results = path.and_then(|p| self.r_results.get(p));
        let (composed, mut from_r) = rmarkdown::compose(text, results);
        if !results.is_some_and(rmarkdown::Results::has_outputs) && !from_r.is_empty() {
            for d in &mut from_r {
                d.severity = "error";
            }
            return Err(from_r);
        }
        let figures = results.map(|r| r.figures.clone()).unwrap_or_default();
        self.files.loader_mut().figures = figures;
        let (mut markdown, mut warnings) = github::export(self, path, &composed, assets_folder)?;
        markdown.text = rmarkdown::tidy(rmarkdown::without_front_matter(&markdown.text));
        if let Some(results) = path.and_then(|p| self.r_results.get(p)) {
            results.export_figures(&mut markdown, assets_folder, name);
        }
        for mut d in from_r {
            d.severity = "warning";
            warnings.push(d);
        }
        Ok((markdown, warnings))
    }

    /// The HTML tree of what was converted from a Markdown file, within the
    /// limits that such code has.
    pub(crate) fn markdown_html(
        &mut self,
        path: Option<&Path>,
        source: String,
    ) -> Result<(typst_html::HtmlDocument, Vec<Diagnostic>), Vec<Diagnostic>> {
        self.set_markdown(path, source);
        self.run_html().map_err(|mut diagnostics| {
            // Positions would refer to the converted text, which nobody sees.
            for d in &mut diagnostics {
                (d.line, d.column, d.from, d.to) = (None, None, None, None);
            }
            diagnostics
        })
    }

    /// An equation in Typst syntax as LaTeX.
    pub(crate) fn latex_of_typst_math(
        &mut self,
        path: Option<&Path>,
        text: &str,
        block: bool,
    ) -> Result<String, String> {
        let source = markdown::math_call(text, block, Dialect::Typst);
        let (document, _) = self.markdown_html(path, source).map_err(|diagnostics| {
            diagnostics
                .first()
                .map(|d| d.message.clone())
                .unwrap_or_default()
        })?;
        to_markdown::math_in(document.root())
            .map(latex::convert)
            .map(|latex| latex.trim().to_string())
            .ok_or_else(|| "it made no equation".into())
    }

    /// Compile what was last set as an HTML tree.
    fn run_html(
        &mut self,
    ) -> Result<(typst_html::HtmlDocument, Vec<Diagnostic>), Vec<Diagnostic>> {
        let mut library = self.html_library.take().unwrap_or_else(|| {
            let features = [Feature::Html].into_iter().collect();
            let mut library = Library::builder().with_features(features).build();
            crate::html_rules::keep_layout_contents(&mut library.rules);
            LazyHash::new(library)
        });
        std::mem::swap(&mut self.library, &mut library);
        let (document, diagnostics) = self.run::<typst_html::HtmlDocument>();
        std::mem::swap(&mut self.library, &mut library);
        self.html_library = Some(library);

        match document {
            Some(document) => Ok((document, diagnostics)),
            None => Err(diagnostics),
        }
    }

    /// The last compiled document, if it belongs to the file at `path`.
    pub(crate) fn last_document(&self, path: Option<&Path>) -> Option<&PagedDocument> {
        self.last
            .as_ref()
            .filter(|(of, _)| of.as_deref() == path)
            .map(|(_, document)| document)
    }

    /// Render a small piece of Typst, such as an equation being edited, as a
    /// tightly cropped SVG. The open document's top-level `#let` and `#import`
    /// lines come first, so its own definitions work in the preview.
    pub fn render_snippet(
        &mut self,
        path: Option<&Path>,
        document: &str,
        snippet: &str,
    ) -> Result<String, Vec<Diagnostic>> {
        const PAGE: &str = "#set page(width: auto, height: auto, margin: 6pt)\n";
        let preamble = definitions(document);
        let mut attempt = |preamble: &str| {
            self.set_document(path, format!("{preamble}{PAGE}{snippet}\n"));
            let (output, diagnostics) = self.run::<PagedDocument>();
            match output.as_ref().and_then(|d| d.pages().first()) {
                Some(page) => Ok(typst_svg::svg(page, &Default::default())),
                None => Err(diagnostics),
            }
        };
        match attempt(&preamble) {
            // A broken definition elsewhere must not break the preview.
            Err(_) if !preamble.is_empty() => attempt(""),
            result => result,
        }
        // Positions would refer to the temporary source, so drop them.
        .map_err(|mut diagnostics| {
            for d in &mut diagnostics {
                (d.line, d.column, d.from, d.to) = (None, None, None, None);
            }
            diagnostics
        })
    }

    pub(crate) fn library_ref(&self) -> &Library {
        &self.library
    }

    pub(crate) fn root_dir(&self) -> Option<&Path> {
        self.files.loader().root.as_deref()
    }

    fn convert(&self, diagnostic: &SourceDiagnostic) -> Diagnostic {
        let mut out = Diagnostic {
            severity: match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            message: diagnostic.message.to_string(),
            hints: diagnostic.hints.iter().map(|h| h.v.to_string()).collect(),
            file: None,
            line: None,
            column: None,
            from: None,
            to: None,
        };

        // An error raised inside a package is more useful at the call site in
        // the open document. Errors in the project's own files stay where they are.
        let main = self.main();
        let mut span: DiagSpan = diagnostic.span;
        let in_package = span
            .id()
            .is_some_and(|id| matches!(id.root(), VirtualRoot::Package(_)));
        if in_package || span.id().is_none() {
            if let Some(site) = diagnostic.trace.iter().find(|t| t.span.id() == Some(main)) {
                span = site.span.into();
            }
        }
        self.locate(span, &mut out);
        out
    }

    fn locate(&self, span: DiagSpan, out: &mut Diagnostic) {
        let Some(id) = span.id() else { return };
        if id != self.main() {
            out.file = Some(match id.root() {
                VirtualRoot::Project => id.vpath().get_without_slash().to_string(),
                VirtualRoot::Package(spec) => {
                    format!("{spec}{}", id.vpath().get_with_slash())
                }
            });
        }
        let (Some(range), Ok(source)) = (WorldExt::range(self, span), self.source(id)) else {
            return;
        };
        let lines = source.lines();
        if let Some((line, column)) = lines.byte_to_line_column(range.start) {
            out.line = Some(line + 1);
            out.column = Some(column + 1);
        }
        if id == self.main() {
            out.from = lines.byte_to_utf16(range.start);
            out.to = lines.byte_to_utf16(range.end);
        }
    }
}

/// The top-level imports and definitions of a document.
fn definitions(text: &str) -> String {
    use typst::syntax::SyntaxKind::{LetBinding, ModuleImport};
    let root = typst::syntax::parse(text);
    let mut out = String::new();
    for node in LinkedNode::new(&root).children() {
        if matches!(node.kind(), LetBinding | ModuleImport) {
            out.push('#');
            out.push_str(&text[node.range()]);
            out.push('\n');
        }
    }
    out
}

pub(crate) fn file_id(name: &str) -> FileId {
    let vpath = VirtualPath::new(name)
        .or_else(|_| VirtualPath::new(UNTITLED))
        .expect("the fallback file name is a valid path");
    RootedPath::new(VirtualRoot::Project, vpath).intern()
}

/// Syntax highlighting using Typst's own parser.
///
/// Returns flat `[from, to, tag]` triples in UTF-16 offsets, outermost spans
/// first. `tag` indexes into [`highlight_classes`].
pub fn highlight_spans(text: &str) -> Vec<u32> {
    fn walk(node: &LinkedNode, offset: &mut u32, text: &str, out: &mut Vec<u32>) {
        let tag = highlight(node);
        let start = *offset;
        let slot = out.len();
        if let Some(tag) = tag {
            out.extend([start, start, tag as u32]);
        }
        if node.children().len() == 0 {
            let leaf = &text[node.range()];
            *offset += leaf.encode_utf16().count() as u32;
        } else {
            for child in node.children() {
                walk(&child, offset, text, out);
            }
        }
        if tag.is_some() {
            out[slot + 1] = *offset;
        }
    }

    let root = typst::syntax::parse(text);
    let mut out = Vec::new();
    walk(&LinkedNode::new(&root), &mut 0, text, &mut out);
    out
}

/// CSS class for each highlight tag index.
pub fn highlight_classes() -> Vec<&'static str> {
    typst::syntax::Tag::LIST.iter().map(|t| t.css_class()).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::sync::OnceLock;
    use std::sync::{Mutex, MutexGuard};

    /// Font discovery is slow, so the tests share one engine.
    pub(crate) fn engine() -> MutexGuard<'static, Engine> {
        static ENGINE: OnceLock<Mutex<Engine>> = OnceLock::new();
        ENGINE
            .get_or_init(|| Mutex::new(Engine::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("typstview-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn compiles_pages_and_skips_unchanged_ones() {
        let mut engine = engine();
        let text = "= One\n#pagebreak()\n= Two";
        let first = engine.compile(None, text.into(), &[]);
        let pages = first.pages.unwrap();
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().all(|p| p.svg.as_ref().unwrap().starts_with("<svg")));

        let known: Vec<_> = pages.iter().map(|p| p.hash.clone()).collect();
        let again = engine.compile(None, "= One\n#pagebreak()\n= Changed".into(), &known);
        let pages = again.pages.unwrap();
        assert!(pages[0].svg.is_none(), "page 1 did not change");
        assert!(pages[1].svg.is_some(), "page 2 changed");
    }

    #[test]
    fn reports_errors_at_utf16_positions() {
        // The emoji is 4 UTF-8 bytes but 2 UTF-16 units.
        let out = engine().compile(None, "😀\n#nope".into(), &[]);
        assert!(out.pages.is_none());
        let d = &out.diagnostics[0];
        assert_eq!(d.severity, "error");
        assert!(d.message.contains("unknown variable"), "{}", d.message);
        assert_eq!((d.line, d.from, d.to), (Some(2), Some(4), Some(8)));
        assert!(d.file.is_none());
    }

    #[test]
    fn reads_neighbouring_files_and_picks_up_changes() {
        let mut engine = engine();
        let dir = temp_dir("include");
        let main = dir.join("main.typ");
        fs::write(dir.join("part.typ"), "#let x = missing").unwrap();
        let text = "#include \"part.typ\"";

        let broken = engine.compile(Some(&main), text.into(), &[]);
        assert_eq!(broken.diagnostics[0].file.as_deref(), Some("part.typ"));

        fs::write(dir.join("part.typ"), "Fine now").unwrap();
        let fixed = engine.compile(Some(&main), text.into(), &[]);
        assert!(fixed.pages.is_some(), "{:?}", fixed.diagnostics);
        // The main file never has to exist on disk: it comes from the editor.
        assert!(!main.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn untitled_documents_explain_missing_files() {
        let out = engine().compile(None, "#include \"a.typ\"".into(), &[]);
        assert!(out.diagnostics[0].message.contains("save the document first"));
    }

    #[test]
    fn renders_snippets_with_the_documents_definitions() {
        let mut engine = engine();
        let doc = "#let half = $1 / 2$\n= Title";
        let svg = engine.render_snippet(None, doc, "$ #half + x $").unwrap();
        assert!(svg.starts_with("<svg"));
        // A broken definition falls back to rendering without it.
        assert!(engine.render_snippet(None, "#let a = nope", "$x$").is_ok());
        let errors = engine.render_snippet(None, "", "$ nope $").unwrap_err();
        assert_eq!(errors[0].line, None);
    }

    #[test]
    fn exports_pdf() {
        let mut engine = engine();
        let pdf = engine.pdf(None, "Hello $x^2$".into()).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(engine.pdf(None, "#nope".into()).is_err());
    }

    #[test]
    fn highlights_with_utf16_offsets() {
        let spans = highlight_spans("😀 #let a = 1");
        let classes = highlight_classes();
        let tokens: Vec<_> = spans
            .chunks(3)
            .map(|c| (c[0], c[1], classes[c[2] as usize]))
            .collect();
        assert!(tokens.contains(&(4, 7, "typ-key")), "{tokens:?}");
        assert!(tokens.contains(&(12, 13, "typ-num")), "{tokens:?}");
    }
}
