pub mod bibliography;
pub mod constructs;
mod css_color;
pub mod engine;
pub mod export;
mod files;
mod front_matter;
mod github;
mod html_rules;
mod html_tags;
pub mod ide;
mod images;
mod latex;
mod link;
pub mod markdown;
pub mod project;
mod rmarkdown;
pub mod to_markdown;
#[cfg(target_os = "macos")]
mod menu;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use bibliography::{BibEntry, NewEntry};
use constructs::{Construct, Detection};
use engine::{CompileOutput, Engine};
use export::{Format, Outcome};
use ide::{Completions, Hover, SymbolEntry};
use tauri::{Manager, State};

/// The compiler is created on first use because scanning system fonts takes a
/// moment, and kept so later compiles are incremental.
#[derive(Clone, Default)]
struct Compiler(Arc<Mutex<Option<Engine>>>);

impl Compiler {
    /// Run `job` off the UI thread with exclusive access to the engine.
    async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Result<T, String> {
        let slot = self.0.clone();
        tauri::async_runtime::spawn_blocking(move || {
            // If an earlier compile panicked, start over with a fresh engine.
            let mut guard = slot.lock().unwrap_or_else(|poisoned| {
                slot.clear_poison();
                let mut guard = poisoned.into_inner();
                *guard = None;
                guard
            });
            job(guard.get_or_insert_with(Engine::new))
        })
        .await
        .map_err(|e| format!("the Typst compiler crashed: {e}"))
    }
}

#[tauri::command]
async fn compile(
    compiler: State<'_, Compiler>,
    path: Option<PathBuf>,
    text: String,
    known: Vec<String>,
) -> Result<CompileOutput, String> {
    compiler
        .run(move |engine| engine.compile(path.as_deref(), text, &known))
        .await
}

/// Export the editor buffer. Compile errors are returned as data.
#[tauri::command]
async fn export_document(
    compiler: State<'_, Compiler>,
    path: Option<PathBuf>,
    text: String,
    target: PathBuf,
    format: Format,
    overwrite: bool,
) -> Result<Outcome, String> {
    if matches!(format, Format::Markdown) {
        let source = path.clone();
        let folder = export::assets_folder(path.as_deref(), &target);
        let name = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let result = compiler
            .run(move |engine| {
                let path = source.as_deref();
                if engine::is_markdown(path) {
                    engine.github_markdown(path, &text, &folder, &name)
                } else {
                    engine.markdown(path, text, &folder)
                }
            })
            .await?;
        return match result {
            Ok((markdown, warnings)) => {
                let warnings = export::markdown_warnings(warnings, &markdown.notes);
                export::write_markdown(path.as_deref(), &target, &markdown, overwrite, warnings)
            }
            Err(diagnostics) => Ok(Outcome::Failed { diagnostics }),
        };
    }
    let source = path.clone();
    let result = compiler
        .run(move |engine| {
            let path = source.as_deref();
            let single = |bytes| (vec![bytes], Vec::new());
            match format {
                Format::Pdf => engine.pdf(path, text).map(single).map(Ok),
                Format::Html => engine
                    .html(path, text)
                    .map(|(html, warnings)| Ok((vec![html.into_bytes()], warnings))),
                Format::Markdown => unreachable!("handled above"),
                Format::Png { .. } | Format::Svg => engine.paged(path, text).map(|document| {
                    export::images(&document, format).map(|pages| (pages, Vec::new()))
                }),
            }
        })
        .await?;
    match result {
        Ok(rendered) => {
            let (contents, warnings) = rendered?;
            export::write(path.as_deref(), &target, &contents, overwrite, warnings)
        }
        Err(diagnostics) => Ok(Outcome::Failed { diagnostics }),
    }
}

/// Run the code of an R Markdown file. What it gives, including an error in the
/// code, shows in the next compile. `false` if it was stopped.
#[tauri::command]
async fn run_r(
    compiler: State<'_, Compiler>,
    running: State<'_, rmarkdown::Running>,
    path: PathBuf,
    text: String,
) -> Result<bool, String> {
    let running = running.inner().clone();
    // Without the compiler's lock, so that typing and preview go on meanwhile.
    let file = path.clone();
    let ran = tauri::async_runtime::spawn_blocking(move || rmarkdown::run(&file, &text, &running))
        .await
        .map_err(|e| format!("running R failed: {e}"))??;
    match ran {
        rmarkdown::Ran::Stopped => Ok(false),
        rmarkdown::Ran::Finished(result) => {
            compiler
                .run(move |engine| engine.store_r(&path, result))
                .await?;
            Ok(true)
        }
    }
}

#[tauri::command]
fn stop_r(running: State<'_, rmarkdown::Running>) {
    running.stop();
}

#[tauri::command]
async fn create_project(parent: PathBuf, name: String) -> Result<project::Created, String> {
    project::create(&parent, &name)
}

#[tauri::command]
async fn highlight(text: String) -> Vec<u32> {
    engine::highlight_spans(&text)
}

#[tauri::command]
fn highlight_classes() -> Vec<&'static str> {
    engine::highlight_classes()
}

#[tauri::command]
async fn complete(
    compiler: State<'_, Compiler>,
    path: Option<PathBuf>,
    text: String,
    offset: usize,
    explicit: bool,
) -> Result<Option<Completions>, String> {
    compiler
        .run(move |engine| engine.complete(path.as_deref(), text, offset, explicit))
        .await
}

#[tauri::command]
async fn hover(
    compiler: State<'_, Compiler>,
    path: Option<PathBuf>,
    text: String,
    offset: usize,
    before: bool,
) -> Result<Option<Hover>, String> {
    compiler
        .run(move |engine| engine.hover(path.as_deref(), text, offset, before))
        .await
}

#[tauri::command]
async fn symbols(compiler: State<'_, Compiler>) -> Result<Vec<SymbolEntry>, String> {
    compiler.run(|engine| engine.symbols()).await
}

#[tauri::command]
fn mode_at(text: String, offset: usize) -> &'static str {
    ide::mode_at(&text, offset)
}

/// A preview for a visual editor: the SVG, or why there is none.
#[tauri::command]
async fn render_snippet(
    compiler: State<'_, Compiler>,
    path: Option<PathBuf>,
    document: String,
    snippet: String,
) -> Result<String, String> {
    compiler
        .run(move |engine| engine.render_snippet(path.as_deref(), &document, &snippet))
        .await?
        .map_err(|errors| {
            let messages: Vec<String> = errors.into_iter().map(|d| d.message).collect();
            messages.join("\n")
        })
}

#[tauri::command]
async fn detect_construct(text: String, offset: usize) -> Option<Detection> {
    constructs::detect(&text, offset)
}

#[tauri::command]
fn render_construct(construct: Construct, in_code: bool, indent: String) -> Result<String, String> {
    constructs::render(&construct, in_code, &indent)
}

#[tauri::command]
async fn markdown_to_typst(markdown: String) -> String {
    markdown::to_typst(&markdown)
}

#[tauri::command]
async fn bibliography_entries(document: PathBuf, file: String) -> Result<Vec<BibEntry>, String> {
    bibliography::list(&bibliography::resolve(&document, &file)?)
}

#[tauri::command]
async fn add_bibliography_entry(
    document: PathBuf,
    file: String,
    entry: NewEntry,
) -> Result<(), String> {
    bibliography::add(&bibliography::resolve(&document, &file)?, &entry)
}

/// The path to write in the document for a file the user picked.
#[tauri::command]
fn document_relative_path(document: PathBuf, target: PathBuf) -> Result<String, String> {
    files::relative_to_document(&document, &target)
}

/// Bring a dropped picture file into the document's folder.
#[tauri::command]
async fn import_image(document: PathBuf, source: PathBuf) -> Result<String, String> {
    images::import(&document, &source)
}

/// Save a pasted picture beside the document. `data` is base64.
#[tauri::command]
async fn save_image(document: PathBuf, name: String, data: String) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| e.to_string())?;
    images::save(&document, &name, &bytes)
}

#[tauri::command]
async fn read_file(path: PathBuf) -> Result<String, String> {
    files::read_text(&path)
}

#[tauri::command]
async fn write_file(path: PathBuf, text: String) -> Result<(), String> {
    files::write_atomic(&path, text.as_bytes())
}

/// Gray out these items of the menu bar, and enable the others. Only macOS
/// has a menu bar; elsewhere this does nothing.
#[tauri::command]
fn set_menu_disabled(app: tauri::AppHandle, disabled: Vec<String>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    menu::set_disabled(&app, &disabled).map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = (app, disabled);
    Ok(())
}

/// Open a link of the preview in the browser or mail program.
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    link::open(&url)
}

/// The document named on the command line, if any: `typstview notes.typ`.
#[tauri::command]
fn startup_file() -> Option<PathBuf> {
    let arg = std::env::args_os().nth(1)?;
    let path = Path::new(&arg);
    // Under `tauri dev` the process starts in src-tauri, so also try the
    // folder the command was typed in.
    let candidates = [
        std::path::absolute(path).ok(),
        std::env::var_os("INIT_CWD").map(|dir| Path::new(&dir).join(path)),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

pub fn run() {
    let compiler = Compiler::default();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(compiler.clone())
        .manage(rmarkdown::Running::default())
        .setup(move |_app| {
            // Warm up the compiler while the window loads.
            let compiler = compiler.clone();
            tauri::async_runtime::spawn(async move {
                let _ = compiler.run(|_| ()).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            compile,
            export_document,
            create_project,
            highlight,
            highlight_classes,
            read_file,
            write_file,
            open_link,
            startup_file,
            set_menu_disabled,
            complete,
            hover,
            symbols,
            mode_at,
            render_snippet,
            detect_construct,
            render_construct,
            markdown_to_typst,
            bibliography_entries,
            add_bibliography_entry,
            document_relative_path,
            import_image,
            save_image,
            run_r,
            stop_r
        ]);

    // macOS needs a menu bar. Windows and Linux use the in-window toolbar.
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::build).on_menu_event(menu::forward);

    builder
        .build(tauri::generate_context!())
        .expect("failed to start TypstView")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<rmarkdown::Running>().stop();
            }
        });
}
