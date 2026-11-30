//! Exporting pages as images, and writing the exported files, including
//! Markdown and its images.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use typst::utils::Scalar;
use typst_layout::PagedDocument;

use crate::engine::Diagnostic;
use crate::files;
use crate::to_markdown::Markdown;

/// Larger images than this (about 400 MB in memory) are refused.
const MAX_PIXELS: f64 = 100_000_000.0;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Format {
    Pdf,
    /// `ppi` is the resolution in pixels per inch.
    Png { ppi: f64 },
    Svg,
    Html,
    Markdown,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Outcome {
    Done {
        files: Vec<String>,
        warnings: Vec<Diagnostic>,
    },
    /// Other files that would be replaced: numbered pages, or the images of a
    /// Markdown file. Nothing has been written.
    Exists { files: Vec<String> },
    Failed { diagnostics: Vec<Diagnostic> },
}

/// One file per page.
pub fn images(document: &PagedDocument, format: Format) -> Result<Vec<Vec<u8>>, String> {
    document
        .pages()
        .iter()
        .map(|page| match format {
            Format::Svg => Ok(typst_svg::svg(page, &Default::default()).into_bytes()),
            Format::Png { ppi } => {
                if !(1.0..=2400.0).contains(&ppi) {
                    return Err("the resolution must be between 1 and 2400 ppi".into());
                }
                let scale = ppi / 72.0;
                let size = page.frame.size();
                if size.x.to_pt() * size.y.to_pt() * scale * scale > MAX_PIXELS {
                    return Err(
                        "a page is too large for this resolution; choose a lower one".into(),
                    );
                }
                let options = typst_render::RenderOptions {
                    pixel_per_pt: Scalar::new(scale),
                    render_bleed: false,
                };
                typst_render::render(page, &options)
                    .encode_png()
                    .map_err(|e| format!("could not encode the PNG: {e}"))
            }
            Format::Pdf | Format::Html | Format::Markdown => {
                Err("this format is not made of page images".into())
            }
        })
        .collect()
}

/// Where each of `count` pages goes: `target` itself for a single page,
/// otherwise `name-1.png`, `name-2.png` and so on, zero-padded to sort.
pub fn page_paths(target: &Path, count: usize) -> Vec<PathBuf> {
    if count == 1 {
        return vec![target.to_path_buf()];
    }
    let stem = target.file_stem().unwrap_or_default().to_string_lossy();
    let extension = target
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let width = count.to_string().len();
    (1..=count)
        .map(|n| target.with_file_name(format!("{stem}-{n:0width$}{extension}")))
        .collect()
}

/// Write the exported files. The save dialog has already confirmed replacing
/// `target`, but not any numbered page files, so those need `overwrite`.
pub fn write(
    source: Option<&Path>,
    target: &Path,
    contents: &[Vec<u8>],
    overwrite: bool,
    warnings: Vec<Diagnostic>,
) -> Result<Outcome, String> {
    let paths = page_paths(target, contents.len());
    if source.is_some_and(|s| paths.iter().any(|p| p == s)) {
        return Err("refusing to overwrite the source document".into());
    }
    let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !overwrite && paths.len() > 1 {
        let existing: Vec<String> = paths.iter().filter(|p| p.exists()).map(name).collect();
        if !existing.is_empty() {
            return Ok(Outcome::Exists { files: existing });
        }
    }
    for (path, bytes) in paths.iter().zip(contents) {
        files::write_atomic(path, bytes)?;
    }
    Ok(Outcome::Done {
        files: paths.iter().map(name).collect(),
        warnings,
    })
}

/// The folder for the images of the Markdown file `target`.
pub fn assets_folder(target: &Path) -> String {
    let stem = target.file_stem().unwrap_or_default().to_string_lossy();
    format!("{stem}_files")
}

/// Write a Markdown file, with any images in a folder beside it. The save
/// dialog has confirmed replacing `target`, but replacing a different image
/// needs `overwrite`.
pub fn write_markdown(
    source: Option<&Path>,
    target: &Path,
    markdown: &Markdown,
    overwrite: bool,
    warnings: Vec<Diagnostic>,
) -> Result<Outcome, String> {
    let folder = assets_folder(target);
    let directory = target.with_file_name(&folder);
    let assets: Vec<(PathBuf, String, &[u8])> = markdown
        .assets
        .iter()
        .map(|(name, bytes)| {
            (directory.join(name), format!("{folder}/{name}"), bytes.as_slice())
        })
        .collect();
    if source.is_some_and(|s| s == target || assets.iter().any(|(path, ..)| path == s)) {
        return Err("refusing to overwrite the source document".into());
    }
    if !overwrite {
        let replaced: Vec<String> = assets
            .iter()
            .filter(|(path, _, bytes)| {
                path.exists() && !std::fs::read(path).is_ok_and(|old| old == *bytes)
            })
            .map(|(_, name, _)| name.clone())
            .collect();
        if !replaced.is_empty() {
            return Ok(Outcome::Exists { files: replaced });
        }
    }
    if !assets.is_empty() {
        std::fs::create_dir_all(&directory)
            .map_err(|e| format!("{}: {e}", directory.display()))?;
    }
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let mut files = vec![name.into_owned()];
    // The images first, so the Markdown never points at nothing.
    for (path, name, bytes) in assets {
        files::write_atomic(&path, bytes)?;
        files.push(name);
    }
    files::write_atomic(target, markdown.text.as_bytes())?;
    Ok(Outcome::Done { files, warnings })
}

/// Typst's warnings about its HTML export, as they apply to Markdown, followed
/// by what the Markdown conversion left out.
pub fn markdown_warnings(warnings: Vec<Diagnostic>, notes: &[String]) -> Vec<Diagnostic> {
    warnings
        .into_iter()
        // Said of every export, and of page layout, which Markdown never has.
        .filter(|w| {
            !w.message.starts_with("html export is under active development")
                && !w.message.starts_with("page set rule was ignored")
        })
        .map(|mut w| {
            w.message = w
                .message
                .replace("HTML export", "Markdown export")
                .replace("MathML export", "Markdown export");
            w
        })
        .chain(notes.iter().map(|note| Diagnostic::warning(note.clone())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::engine;

    const TWO_PAGES: &str =
        "#set page(width: 100pt, height: 50pt)\nOne $x^2$\n#pagebreak()\nTwo";

    #[test]
    fn renders_each_page_as_png_and_svg() {
        let document = engine().paged(None, TWO_PAGES.into()).unwrap();
        let png = images(&document, Format::Png { ppi: 144.0 }).unwrap();
        assert_eq!(png.len(), 2);
        assert_eq!(&png[0][..8], b"\x89PNG\r\n\x1a\n");
        // Width and height from the PNG header: twice the size in points.
        assert_eq!(&png[0][16..24], [0, 0, 0, 200, 0, 0, 0, 100]);
        let svg = images(&document, Format::Svg).unwrap();
        assert!(svg[1].starts_with(b"<svg"));
        assert!(images(&document, Format::Png { ppi: 0.0 }).is_err());
    }

    #[test]
    fn exports_html_and_leaves_the_preview_compiler_alone() {
        let mut engine = engine();
        let source = "= Title\n*bold* text and $x^2$";
        let (html, _) = engine.html(None, source.into()).unwrap();
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert!(html.contains("<math"), "{html}");
        assert!(engine.html(None, "#nope".into()).is_err());
        // The experimental `html` module exists only during HTML export.
        assert!(engine.paged(None, "#html.div[x]".into()).is_err());
        assert!(engine.html(None, "#html.div[x]".into()).is_ok());
    }

    #[test]
    fn writes_markdown_and_asks_before_replacing_other_images() {
        let dir = std::env::temp_dir().join(format!("typstview-markdown-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a_files")).unwrap();
        let target = dir.join("a.md");
        let image = dir.join("a_files/image-1.png");
        std::fs::write(&image, "mine").unwrap();
        let markdown = Markdown {
            text: "text".into(),
            assets: vec![("image-1.png".into(), b"new".to_vec())],
            notes: Vec::new(),
        };
        let outcome = write_markdown(None, &target, &markdown, false, Vec::new()).unwrap();
        assert!(
            matches!(outcome, Outcome::Exists { ref files } if files == &["a_files/image-1.png"])
        );
        assert!(!target.exists());
        write_markdown(None, &target, &markdown, true, Vec::new()).unwrap();
        assert_eq!(std::fs::read(&image).unwrap(), b"new");
        // Exporting again with the same images asks nothing.
        let outcome = write_markdown(None, &target, &markdown, false, Vec::new()).unwrap();
        assert!(matches!(outcome, Outcome::Done { ref files, .. } if files.len() == 2));
        assert!(write_markdown(Some(&target), &target, &markdown, true, Vec::new()).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn previews_and_exports_markdown_files() {
        let mut engine = engine();
        let path = Path::new("/nowhere/notes.MD");
        let source = "# Title\n\nText with a note.[^1] Math $x^2$.\n\n[^1]: The note.\n";
        let output = engine.compile(Some(path), source.into(), &[]);
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        assert_eq!(output.pages.unwrap().len(), 1);
        assert!(engine.pdf(Some(path), source.into()).unwrap().starts_with(b"%PDF"));
        // A problem cannot be placed in the Markdown, so no position is given.
        let broken = engine.compile(Some(path), "![x](missing.png)".into(), &[]);
        assert!(broken.pages.is_none());
        assert!(broken.diagnostics.iter().all(|d| d.line.is_none() && d.from.is_none()));
        assert!(engine.html(Some(path), source.into()).is_err());
        assert!(engine.markdown(Some(path), source.into(), "f").is_err());
        // The same text under a Typst name is not converted.
        assert!(engine.compile(Some(Path::new("/nowhere/a.typ")), source.into(), &[]).pages.is_none());
    }

    #[test]
    fn numbers_pages_and_asks_before_replacing_them() {
        assert_eq!(page_paths(Path::new("/o/a.png"), 1), [Path::new("/o/a.png")]);
        let ten = page_paths(Path::new("/o/a.png"), 10);
        assert_eq!(ten[0], Path::new("/o/a-01.png"));
        assert_eq!(ten[9], Path::new("/o/a-10.png"));

        let dir = std::env::temp_dir().join(format!("typstview-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("a.svg");
        std::fs::write(dir.join("a-2.svg"), "keep").unwrap();
        let pages = [b"1".to_vec(), b"2".to_vec()];
        let outcome = write(None, &target, &pages, false, Vec::new()).unwrap();
        assert!(matches!(outcome, Outcome::Exists { ref files } if files == &["a-2.svg"]));
        assert!(!dir.join("a-1.svg").exists());
        write(None, &target, &pages, true, Vec::new()).unwrap();
        assert_eq!(std::fs::read(dir.join("a-2.svg")).unwrap(), b"2");
        let source = dir.join("a-1.svg");
        assert!(write(Some(&source), &target, &pages, true, Vec::new()).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
