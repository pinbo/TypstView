//! Bringing pasted and dropped pictures into the document's folder.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use crate::files::relative_to_document;

/// The folder beside the document that new pictures go in.
const FOLDER: &str = "images";

/// What Typst can display.
const SUPPORTED: [&str; 7] = ["png", "jpg", "jpeg", "gif", "svg", "webp", "pdf"];

/// Make the picture at `source` usable by the document, and return the path to
/// write in it. A file already in the document's folder stays where it is;
/// any other is copied into `images`.
pub fn import(document: &Path, source: &Path) -> Result<String, String> {
    let name = source
        .file_name()
        .ok_or_else(|| format!("{} is not a file path", source.display()))?
        .to_string_lossy();
    let name = clean_name(&name)?;
    if let Ok(inside) = relative_to_document(document, source) {
        return Ok(inside);
    }
    let bytes = fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
    store(document, &name, &bytes)
}

/// Save a picture that exists only in memory, such as a screenshot, under
/// `images`. An identical file is reused; a different one is never replaced.
pub fn save(document: &Path, name: &str, bytes: &[u8]) -> Result<String, String> {
    store(document, &clean_name(name)?, bytes)
}

fn store(document: &Path, name: &str, bytes: &[u8]) -> Result<String, String> {
    let folder = document
        .parent()
        .ok_or("the document has no folder")?
        .join(FOLDER);
    let fail = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(&folder).map_err(|e| fail(&folder, e))?;

    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    for number in 1..1000 {
        let candidate = if number == 1 {
            name.to_string()
        } else {
            format!("{stem}-{number}.{extension}")
        };
        let path = folder.join(&candidate);
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(fail(&path, e));
                }
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if fs::read(&path).map_or(true, |existing| existing != bytes) {
                    continue;
                }
            }
            Err(e) => return Err(fail(&path, e)),
        }
        return Ok(format!("{FOLDER}/{candidate}"));
    }
    Err(format!("{} has too many files named {name}", folder.display()))
}

/// A file name that needs no quoting or escaping in Typst or Markdown.
fn clean_name(name: &str) -> Result<String, String> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let extension = extension.to_ascii_lowercase();
    if !SUPPORTED.contains(&extension.as_str()) {
        return Err(format!(
            "Typst cannot display {name}. Use a PNG, JPEG, GIF, SVG, WebP or PDF file."
        ));
    }
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_whitespace() || c.is_control() || "()<>[]{}#%?*:|\"'`\\/".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    // A leading dot would hide the file.
    let stem = stem.trim_matches(['-', '.']);
    let stem = if stem.is_empty() { "picture" } else { stem };
    Ok(format!("{stem}.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "typstview-images-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("project")).unwrap();
        dir
    }

    #[test]
    fn never_replaces_a_different_picture() {
        let dir = folder("save");
        let document = dir.join("project/main.typ");
        assert_eq!(save(&document, "a.png", b"one").unwrap(), "images/a.png");
        assert_eq!(save(&document, "a.png", b"one").unwrap(), "images/a.png");
        assert_eq!(save(&document, "a.png", b"two").unwrap(), "images/a-2.png");
        assert_eq!(fs::read(dir.join("project/images/a.png")).unwrap(), b"one");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copies_only_pictures_from_outside() {
        let dir = folder("import");
        let document = dir.join("project/main.md");
        let outside = dir.join("My Plot (1).PNG");
        fs::write(&outside, b"x").unwrap();
        assert_eq!(import(&document, &outside).unwrap(), "images/My-Plot--1.png");
        assert!(outside.exists());

        let inside = dir.join("project/b.jpg");
        fs::write(&inside, b"y").unwrap();
        assert_eq!(import(&document, &inside).unwrap(), "b.jpg");
        assert_eq!(fs::read_dir(dir.join("project/images")).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_what_typst_cannot_show() {
        let dir = folder("refuse");
        let document = dir.join("project/main.typ");
        assert!(save(&document, "a.heic", b"x").unwrap_err().contains("cannot display"));
        assert!(!dir.join("project/images").exists());
        assert_eq!(clean_name("../.png").unwrap(), "picture.png");
        assert_eq!(clean_name("图 表.svg").unwrap(), "图-表.svg");
        fs::remove_dir_all(dir).unwrap();
    }
}
