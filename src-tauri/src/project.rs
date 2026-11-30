//! Creating a new project: a folder of starter files under Git.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::constructs::string_literal;

#[derive(Debug, Serialize)]
pub struct Created {
    /// The file to open.
    pub main: PathBuf,
    /// Set when the files were created but Git could not be set up.
    pub warning: Option<String>,
}

const TEMPLATE: &str = r#"// The look of the document. `main.typ` applies it with a show rule.
#let project(title: "", authors: (), body) = {
  // `("Ada")` is just a string, so accept one name as well as a list of names.
  let authors = if type(authors) == str { (authors,) } else { authors }
  set document(title: title, author: authors)
  set page(paper: "us-letter", margin: 1in, numbering: "1")
  set text(font: "Libertinus Serif", size: 12pt, lang: "en")
  set par(justify: true)
  set heading(numbering: "1.1")

  // Center with `set` rules: HTML export drops content wrapped in `align(..)`.
  show std.title: set align(center)
  std.title()
  if authors.len() > 0 {
    block(width: 100%, {
      set align(center)
      authors.join(", ")
    })
  }

  body
}
"#;

const MAIN: &str = r#"#import "template.typ": project

#show: project.with(
  title: {title},
  authors: (),
)

#include "sections/introduction.typ"

#bibliography("refs.bib")
"#;

const INTRODUCTION: &str = r#"= Introduction

Start writing here. Cite entries from `refs.bib` like this @knuth1984.

Keep images in the `figures` folder. Typst reads paths relative to the file
that uses them, so from this file write `image("../figures/name.png")`.
"#;

const BIBLIOGRAPHY: &str = r#"@article{knuth1984,
  title = {Literate Programming},
  author = {Knuth, Donald E.},
  journal = {The Computer Journal},
  year = {1984},
}
"#;

const README: &str = r#"# {name}

A [Typst](https://typst.app/docs/) document.

| File | Contents |
|---|---|
| `main.typ` | The document. Open and export this file. |
| `template.typ` | Page, font and heading settings. |
| `sections/` | The text, one file per part. |
| `refs.bib` | Bibliography entries. |
| `figures/` | Images. |

Build a PDF with TypstView's *Export PDF*, or with the Typst command line:

```sh
typst compile main.typ
```
"#;

/// Output of `typst compile` and TypstView's exports of `main.typ`, and files
/// that operating systems leave behind.
const GITIGNORE: &str = "/*.pdf\n/main*.png\n/main*.svg\n/main.html\n/main.md\n/main_files/\n.DS_Store\nThumbs.db\n";

/// A name that is a valid folder name on macOS, Windows and Linux.
fn check_name(name: &str) -> Result<(), String> {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let base = name.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let numbered_device = base.len() == 4
        && (base.starts_with("com") || base.starts_with("lpt"))
        && base.ends_with(|c: char| c.is_ascii_digit());
    if name.is_empty() {
        Err("enter a name for the project".into())
    } else if name.chars().any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
        Err(r#"the name cannot contain / \ : * ? " < > |"#.into())
    } else if name.starts_with('.') || name.ends_with('.') || name.ends_with(' ') {
        Err("the name cannot start with a dot, or end with a dot or space".into())
    } else if RESERVED.contains(&base.as_str()) || numbered_device {
        Err(format!("\"{name}\" is reserved by Windows; choose another name"))
    } else {
        Ok(())
    }
}

/// Create `parent/name` with starter files and an empty Git repository. The
/// folder may already exist only if it is empty; nothing is ever replaced.
pub fn create(parent: &Path, name: &str) -> Result<Created, String> {
    let name = name.trim();
    check_name(name)?;
    if !parent.is_absolute() || !parent.is_dir() {
        return Err("choose an existing folder to create the project in".into());
    }
    let root = parent.join(name);
    let fail = |e: std::io::Error| format!("{}: {e}", root.display());
    if root.exists() {
        if !root.is_dir() || fs::read_dir(&root).map_err(fail)?.next().is_some() {
            return Err(format!(
                "{} already exists and is not an empty folder",
                root.display()
            ));
        }
    } else {
        fs::create_dir(&root).map_err(fail)?;
    }

    let files = [
        ("main.typ", MAIN.replace("{title}", &string_literal(name))),
        ("template.typ", TEMPLATE.to_string()),
        ("sections/introduction.typ", INTRODUCTION.to_string()),
        ("refs.bib", BIBLIOGRAPHY.to_string()),
        // Git does not track empty folders.
        ("figures/.gitkeep", String::new()),
        ("README.md", README.replace("{name}", name)),
        (".gitignore", GITIGNORE.to_string()),
    ];
    for (file, contents) in files {
        let path = root.join(file);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(fail)?;
        }
        fs::File::create_new(&path)
            .and_then(|mut f| f.write_all(contents.as_bytes()))
            .map_err(fail)?;
    }

    Ok(Created {
        main: root.join("main.typ"),
        warning: git_init(&root)
            .err()
            .map(|e| format!("The project was created, but Git was not set up: {e}")),
    })
}

/// `git init` with the Git installed on this computer.
fn git_init(folder: &Path) -> Result<(), String> {
    let mut command = Command::new("git");
    command.arg("init").arg("--quiet").current_dir(folder);
    // These would point Git at some other repository.
    for variable in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(variable);
    }
    // No console window flashing up.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let output = command
        .output()
        .map_err(|e| format!("could not run git ({e}). Install Git, then run `git init` there."))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::engine;

    #[test]
    fn creates_a_repository_whose_document_compiles() {
        let parent = std::env::temp_dir().join(format!("typstview-project-{}", std::process::id()));
        fs::create_dir_all(&parent).unwrap();
        let name = "My \u{2764} paper #1 [draft]";
        let created = create(&parent, name).unwrap();
        assert_eq!(created.warning, None);
        let root = parent.join(name);
        assert!(root.join(".git/HEAD").is_file());
        for file in ["template.typ", "README.md", ".gitignore", "figures/.gitkeep"] {
            assert!(root.join(file).is_file(), "{file}");
        }

        let text = fs::read_to_string(&created.main).unwrap();
        let output = engine().compile(Some(&created.main), text.clone(), &[]);
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);
        // The title and authors must survive HTML export too.
        let with_author = text.replace("authors: ()", "authors: (\"Ada Example\",)");
        let (html, _) = engine().html(Some(&created.main), with_author.clone()).unwrap();
        let (markdown, _) = engine()
            .markdown(Some(&created.main), with_author.clone(), "main_files")
            .unwrap();
        for part in ["Ada Example", "Introduction", "Literate Programming"] {
            assert!(markdown.text.contains(part), "{part}: {}", markdown.text);
        }
        assert!(html.contains("<h1") && html.contains("Ada Example"), "{html}");
        let output = engine().compile(Some(&created.main), with_author, &[]);
        assert!(output.diagnostics.is_empty(), "{:?}", output.diagnostics);

        // A second project must not touch the first.
        assert!(create(&parent, name).unwrap_err().contains("already exists"));
        // One name works with or without the comma that makes a Typst array.
        for authors in [r#"("Ada Example")"#, r#""Ada Example""#] {
            let one = text.replace("authors: ()", &format!("authors: {authors}"));
            let output = engine().compile(Some(&created.main), one.clone(), &[]);
            assert!(output.diagnostics.is_empty(), "{authors}: {:?}", output.diagnostics);
            let (html, _) = engine().html(Some(&created.main), one).unwrap();
            assert!(html.contains("Ada Example"), "{html}");
        }

        fs::create_dir(parent.join("empty")).unwrap();
        create(&parent, "empty").unwrap();
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn rejects_unsafe_names_and_missing_folders() {
        for name in ["", "  ", "..", ".hidden", "a/b", "a\\b", "end.", "CON", "lpt1.txt"] {
            assert!(check_name(name.trim()).is_err(), "{name:?}");
        }
        assert!(check_name("console").is_ok());
        assert!(create(Path::new("relative"), "x").is_err());
    }
}
