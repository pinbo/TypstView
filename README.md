# TypstView

A cross-platform desktop editor for [Typst](https://typst.app): source on one
side, live preview on the other. It follows the core workflow of TypstEdit (a
macOS-only SwiftUI app) on a stack that also targets Windows and Linux.

This is a first version. It has been **run only on macOS (Apple Silicon)**. See
[Test status](#test-status).

## Features

- Source editor and live preview side by side, with a draggable divider and
  editor-only, split and preview-only layouts.
- The preview follows the editor buffer as you type. Saving is not required.
- Syntax highlighting from Typst's own parser (CodeMirror's for Markdown).
- Line wrapping, on by default (toggle: **Wrap** or Alt/Option+Z).
- Compile errors and warnings: underlined in the editor, marked in the gutter and
  listed in a panel. Click an entry for the open document to jump to it. While the
  document has errors, the last good preview stays visible, dimmed.
- Several files open at once, in [tabs](#tabs).
- [Markdown files](#markdown-files), with Markdown formatting commands and a
  preview.
- [R Markdown files](#r-markdown-files), run with the R on your computer.
- New, open, save, save as, drag and drop, and `typstview file.typ` on the command line.
- Pasting or dropping a picture adds it to the document (see [Pictures](#pictures)).
- New projects with a Git repository (see [Projects](#projects)).
- Export of the current buffer as PDF, PNG, SVG, HTML or Markdown (see
  [Export](#export)).
- Preview zoom and fit to width.
- Search and replace in the open file, undo/redo, bracket matching and closing.
- Light and dark appearance, following the system.
- Protection against losing work: a prompt for unsaved changes, a recovery copy
  of unsaved text, a warning before overwriting a file changed by another
  program, and saves that go through a temporary file.
- CRLF line endings and a UTF-8 BOM are preserved. (A file that mixes line
  endings is saved with CRLF.)

## Pictures

Paste a picture, such as a screenshot, or drop picture files on the window. In a
Typst file this writes a `#figure(..)` with the cursor in its caption; in a
Markdown file, `![](..)` with the cursor in the description.

- Pictures are copied into an `images` folder beside the document, which is made
  if needed. A file already in the document's folder is linked where it is.
- Nothing is overwritten: an identical file is reused, and a different one with
  the same name gets `-2`, `-3` and so on. Spaces and punctuation that would need
  escaping become `-`. Screenshots are named `pasted-<date>-<time>.png`.
- A dropped picture goes on the line you drop it on, or at the cursor if you
  drop it outside the editor.
- PNG, JPEG, GIF, SVG, WebP and PDF work; HEIC, TIFF and others are refused,
  since Typst cannot display them.
- An untitled document is saved first, because the folder goes beside it.
- Undo removes the text but keeps the copied file.

## Tabs

**New** (or **+** beside the tabs) and **Open** add a tab; the open window and
drag and drop accept several files. (Dropped [pictures](#pictures) are inserted
instead.) Opening a file that already has a tab goes to
that tab. An untitled tab with nothing typed in it gives way to the file you open.

- Each tab keeps its own text, undo history, cursor, scroll positions and
  preview. Wrapping, layout and zoom apply to all tabs.
- A dot marks unsaved changes. Files with the same name also show their folder.
- Close a tab with its **×**, a middle click or Mod+W; unsaved changes are asked
  about first. Closing the last tab leaves an empty one, and Mod+W on that closes
  the window. Quitting asks about each unsaved tab.
- The next launch reopens the tabs, and offers to restore unsaved text.
- A file without unsaved changes is reloaded when you switch to its tab if
  another program changed it.
- **The preview and export are of the tab in front**, compiled on its own. It
  reads the other files **as saved on disk**: after editing an included file in
  one tab, save it to see the change in the main file's tab. In a new project,
  the section file's own tab reports the citation as an error, because the
  bibliography is in `main.typ`.

## Markdown files

A tab whose file ends in `.md` or `.markdown` edits Markdown. To start one, save
a new tab under such a name.

- **Highlighting** is CodeMirror's. Enter continues lists and quotes.
- **These write Markdown**, with the usual shortcuts: bold, italic,
  strikethrough, inline code, headings, bullet and numbered lists, block quote,
  code block, comment (`<!-- -->`), link, image, footnote, and the symbol picker
  (which inserts the character). Link, image and footnote insert text to fill in;
  they do not open the visual editors. **Highlight, subscript and superscript**
  write `<mark>`, `<sub>` and `<sup>` tags. **Text color** writes a `<span>`.
- **Everything else is grayed out** in the toolbar and the macOS menu, and its
  shortcut says it is not available: underline, term list, equation,
  table, quote and code editors, citations, bibliography, outline, Edit at Cursor, snippets, the Markdown-to-Typst commands,
  and HTML export. There is no autocomplete or hover help.
- **Export as… → GitHub Markdown** writes a copy
  [with its Typst evaluated](#export-for-github).
- **Typst code** in `typ` blocks and inline code is
  [run](#running-typst-code).
- **Preview and PDF, PNG and SVG export** convert the file to Typst, on US Letter
  paper with 1in margins and Typst's default font. It looks like a typeset
  document, not like a web page or GitHub:
  - **Math** between `$` or `$$` may be in Typst or LaTeX syntax (see below).
  - **HTML:** `<sub>`, `<sup>`, `<mark>`, `<br>`, `<img>` and colored `<span>`s
    work (see below).
    Other inline tags, such as `<u>`, are ignored and their text kept, so some
    of what TypstView's own Markdown export writes has no effect.
  - Front matter and HTML comments are hidden. Front matter can hold
    [page, text and paragraph settings](#page-text-and-paragraph-settings).
  - Local images are shown. Web images become links.
  - Links to headings in the same file are plain text.
  - Errors, such as a missing image, are listed without a line number and
    cannot be clicked.

### Page, text and paragraph settings

Front matter at the very top of a file can set Typst's
[page](https://typst.app/docs/reference/layout/page/),
[text](https://typst.app/docs/reference/text/text/) and
[par](https://typst.app/docs/reference/model/par/) settings for its preview and
export:

```markdown
---
page:
  paper: a4
  margin: 2cm          # or indented x: and y:
  numbering: "1"
text:
  font: New Computer Modern
  size: 11pt
  fill: "#333333"
par:
  justify: true
  leading: 0.8em
---
```

- Each name is a parameter in Typst's documentation. Settings you leave out keep
  the defaults above (US Letter, 1in margins).
- A value is written as in Typst: `11pt`, `true`, `center`, `navy`,
  `rgb("#333")`, `(x: 2cm, y: 1in)`. Other words are taken as text, so quotes are
  not needed around `a4` or a font's name. Several fonts are `[A, B]`.
- This is YAML: indent with spaces, and put quotes around a color that starts with
  `#`, which otherwise begins a comment. Typst's own form also works:
  `text: (size: 11pt, lang: "fr")`.
- A setting Typst does not accept is skipped, with a warning that names it. A
  font Typst cannot find is also warned about. If the front matter is not valid
  YAML, none of the settings apply.
- Only plain values are accepted: numbers, lengths, text, lists, sums, and the
  color functions `rgb`, `luma`, `cmyk`, `oklab` and `oklch`. Anything else is
  treated as text, so front matter **cannot run code**. Content such as headers
  cannot be written here; set it in a [`typ` block](#running-typst-code).
- HTML images wider than a line are reduced to fit the default page, so with
  narrower lines a wide `<img>` may still stick out.
- *Paste Markdown as Typst* leaves these settings out. Other Markdown viewers
  ignore them.

### Running Typst code

Somewhat as R Markdown runs R, preview and PDF, PNG and SVG export run Typst
code in a Markdown file:

````markdown
```typ
#set page(footer: context [My CV #h(1fr) #counter(page).display("1/1", both: true)])
#let scores = (1, 2, 3)
```

The total is `typ #scores.sum()`.
````

- A block marked `typ` or `{typ}` is Typst markup, as in a `.typ` file. Only
  its **result** is shown, not its code.
- Inline code runs if it is `typ`, a space, and then markup beginning with `#`.
  Other inline code, including `` `typst #today` ``, is ordinary code.
- To **show code without running it**, mark the block `typst`. Other languages and
  indented blocks are never run.
- What a block defines or sets (`#let`, `#set`, `#show`) holds for the text and
  blocks after it. Inside a block quote it holds only within the quote. What
  inline code defines holds only there. Put page settings at the top of the file:
  later ones start a new page.
- Math does not see variables defined by code.
- Code can load **only images and the math package**: it cannot read data files,
  `#import` other files or use other packages.
- A mistake in the code is an error without a line number, and the last good
  preview stays.
- *Paste Markdown as Typst* does not run code; it stays as code. Other Markdown
  viewers show it as code too.
- **Opening a Markdown file runs its code** to show the preview. The file limits
  above apply, but code can still make compiling slow or change what is shown.

### Export for GitHub

**Export as… → GitHub Markdown** (File → Export GitHub Markdown… on macOS) saves a
copy that GitHub can show without Typst, named `name-github.md` unless you choose
otherwise. The file you are editing cannot be chosen.

The copy is your source, as written, except for these:

| In your file | In the copy |
|---|---|
| `typ` and `{typ}` blocks, and inline `typ` code | What they produce, as Markdown. A block that shows nothing is removed |
| Typst math | LaTeX. LaTeX math stays as written |
| `x^2^`, `H~2~O` | `x<sup>2</sup>`, `H<sub>2</sub>O` |
| `page`, `text`, `par` and `math` in front matter | Removed. Other front matter stays |

`typst` blocks, comments, HTML, images and other code stay, so you can still
[show code without running it](#running-typst-code).

- Code runs as in the preview, in one document, in order. What it produces is
  converted as described under [Markdown export](#markdown), by way of Typst's
  experimental HTML export: layout is lost, and drawings such as shapes are left
  out. Images that code makes are saved in a `name-github_files` folder.
- **Only what code writes where it stands is carried over.** Its `set` and `show`
  rules do not change the Markdown that follows, and page headers and footers do
  not appear. Check anything that depends on page numbers or layout.
- A value that is not text, such as a length, appears as code, as in the preview.
- Footnotes that code makes are added at the end, named `[^typ-1]` and so on.
  Links that code makes to places within the document may not work.
- An equation in Typst syntax that cannot be converted stays as written, with a
  warning. A mistake in code stops the export.
- GitHub removes `style`, so colored text appears without its color there.

### Superscript and subscript

`x^2^` is superscript and `H~2~O` is subscript, as in Pandoc; the tags
`<sup>` and `<sub>` work too.

- There can be **no spaces** between the two signs, so `2^10 and 2^20` and
  `~two words~` keep their usual meaning (the latter is strikethrough). Use the
  tags for text with spaces. `~~text~~` is strikethrough as before.
- Without spaces, a pair is a pair: `2^10+2^20` raises `10+2`. Write `\^` or `\~`
  for the sign itself. Code, math and web addresses are left alone.
- **Other viewers differ.** GitHub shows `^2^` as written and `~2~` as
  strikethrough, but supports the tags, which is why the toolbar writes them.

### HTML

- `<sub>`, `<sup>` and `<mark>` become subscript, superscript and highlight. Each
  needs its closing tag within the same paragraph, heading or table cell, and may
  not cross other formatting; otherwise only its text is shown.
- `<span style="color: ..">` colors its text, with the same rules about its
  closing tag. The color may be a CSS name, `#rgb` or `#rrggbb` (with or without
  opacity), `rgb(..)` or `rgba(..)`; `hsl(..)` and CSS variables are not read.
  Names mean what they do in CSS: `red` is `#ff0000`, not Typst's softer red. The
  rest of the style, including `background-color`, is ignored, and a span without
  a color shows as plain text.
- The **Text color** button offers Typst's named colors and a custom one, and
  writes their `#rrggbb` values, so they look like the swatches. With the same
  text selected, it changes or removes the color; it only rewrites spans that set
  nothing else. It colors one paragraph at a time, and does not check whether the
  selection is in code, where the tags would show as text.
- **GitHub removes `style`**, so colors do not show there. Some other Markdown
  viewers do the same.
- `<img>` uses `src`, `alt`, `width` (pixels or `%`) and `height` (pixels). It
  stays in its line. A width larger than the page is reduced to fit, and a height
  in pixels in proportion. Web and `data:` images become links. Other attributes,
  such as `style` and `align`, are ignored.
- A block of HTML on its own lines is converted if its only tags are these and
  `<span>`, `<br>`, `<p>`, `<div>` and `<center>`, whose alignment is ignored.
  Markdown inside such a block may show as written. A block with any other tag, such as `<table>` or
  `<a>`, appears as code.

### Math

`$sum_(k=1)^n k$` and `$\sum_{k=1}^{n} k$` both work, and one file may use both.
Markdown does not say which syntax an equation is in, so TypstView goes by how it
is written:

| The equation has | It is read as |
|---|---|
| A command such as `\frac` or `\,`, or `_{` or `^{` | LaTeX |
| `_(`, `^(` or quoted text | Typst. A mistake is reported, not read as LaTeX |
| A name such as `alpha` or `sum`, `)/`, or an arrow such as `->` or `<=` | Typst, or LaTeX if Typst rejects it (as with `mc^2`) |
| None of these, such as `a_1 + b` | LaTeX, or Typst if that fails |

This is a guess, and it can be wrong without any warning: a mistyped Typst name
with none of the signs in the second row may be typeset as LaTeX letters. To
settle it for a whole file, begin the file with front matter:

```markdown
---
math: typst
---
```

Use `math: latex` for the other. GitHub and most Markdown viewers do not
understand Typst math.

**LaTeX** is typeset by the
[mitex](https://typst.app/universe/package/mitex) package:

- TypstView uses mitex 0.2.7 (Apache-2.0). It is **not part of the app**: Typst
  downloads it (about 112 kB) from Typst Universe the first time a Markdown file
  with LaTeX math is shown, and keeps it in the Typst package cache. **That first time
  needs a connection.** Without the package, LaTeX equations appear as written,
  with a warning (Typst math still works), and the app tries again after a minute.
- An equation mitex cannot typeset, such as one with an unknown or unfinished
  command, appears as written, with a warning that names it. The rest of the file
  still shows. mitex does not cover all of LaTeX, and it accepts some mistakes,
  so check the result.
- **Safety:** Typst math can contain code (`#..`), and mitex runs some of what it
  is given as Typst code. LaTeX equations using `\iftypst` are never given to it,
  but others, such as `\hspace{..}`, can still run code. So while a Markdown file
  is compiled, the only things Typst can load are mitex itself and image files: no other package, including downloads, and no
  other file. Hidden code could still change what the preview shows or make
  compiling slow.
- PDF, PNG and SVG export typeset math the same way, but do not repeat the
  warnings: check the preview first.
- *Paste Markdown as Typst* still keeps math as written, so Typst documents do not
  come to depend on the package.

## R Markdown files

A tab whose file ends in `.Rmd` edits R Markdown. It is a
[Markdown file](#markdown-files), plus R code that you can run. Try
`samples/report.Rmd`.

**You need** [R](https://cran.r-project.org) and its `knitr` package
(`install.packages("knitr")` in R). Pandoc, the `rmarkdown` package and LaTeX
are **not** needed.

- **Run R** (Mod+Shift+K) runs the file's chunks and inline `` `r x` `` code
  from top to bottom, in a new R session, in the file's folder. What they print
  and plot takes their place in the preview and in PDF, PNG and SVG export.
  The text in the editor is run, saved or not. **Stop R** ends a long run.
- **Nothing runs until you press it.** R code can read, change and delete your
  files, so run only files you trust. Your `.Rprofile` is read, as usual.
- You can go on editing the text; results are kept, and match the code that made
  them. A chunk or inline code you change shows as code until the next run, and
  a warning says how many there are. Results that depend on changed code are not
  updated until then.
- Export does not run R: it has what the preview shows. Results are forgotten
  when the app closes.
- A mistake in R stops the run. It is listed with its chunk, and the earlier
  results stay.
- Chunk options are `knitr`'s, such as `echo`, `include`, `eval`, `fig.width`
  and `fig.cap`. Plots are PNG, 7 by 5 inches unless a chunk says otherwise.
- `title`, `author`, `date` and `params` in the front matter work. `output:` and
  its options are ignored, so themes, `toc` and templates have no effect.
- What the `rmarkdown` package adds is not there: HTML widgets, `bookdown`
  references, citations and code in other places of the front matter. Tables
  work as Markdown, such as from `knitr::kable`.
- `typ` blocks still run as Typst.
- **Export as… → GitHub Markdown** saves `name.md` with R's results in place of
  its code, and plots as files in an `images` folder beside it, named
  `name-<chunk>-1.png`. The front matter is left out; the title, author and date
  are at the top of the text. It does not run R: press **Run R** first. Links to
  your own pictures are not changed, so save it in the same folder to keep them.
  Otherwise it is [exported for GitHub](#export-for-github) like any Markdown
  file.
- R is looked for on the `PATH` and in the usual install folders. To use another,
  set `TYPSTVIEW_RSCRIPT` to the path of `Rscript`.

## Projects

**New Project** (File → New Project… on macOS, Mod+Shift+N) asks for a name and
a location, creates the folder and opens its `main.typ`. The folder must be new
or empty; nothing is ever replaced.

```
main.typ                    the document: applies the template, includes sections
template.typ                page (US Letter, 1in), font (Libertinus Serif 12pt), headings
sections/introduction.typ   the first part of the text
refs.bib                    bibliography with one example entry
figures/                    images
README.md
.gitignore                  ignores exports of main.typ and OS clutter
```

It then runs `git init`, using the Git installed on your computer. It makes **no
commit**. If Git is missing or fails, the files are still created and the app
says so. A `typst.toml` is not included: Typst uses it for packages, not
documents. TypstView treats the folder of the open file as the project root, so
files in `sections/` cannot be compiled on their own if they refer to files
outside that folder.

## Export

**Export PDF** (Mod+E) is on the toolbar; the **Export as…** menu next to it (or
the macOS File menu) has the others. All export what is in the editor, saved or
not.

- **PNG** asks for a resolution (72, 144, 300 or 600 ppi). Very large pages are
  refused.
- **PNG and SVG** make one file per page. With several pages, `name.png` becomes
  `name-1.png`, `name-2.png`, … (zero-padded from ten pages), and the app asks
  before replacing any of those.
- **HTML** is a single page and uses Typst's HTML export, which is **experimental
  and incomplete**. Page settings are ignored, and drawings such as shapes and
  lines are left out, along with anything inside them. Warnings are shown after
  the export (hover the status bar message to read all of them); check the result
  before using it.
- **Markdown** (see below).

For HTML and Markdown, TypstView keeps what is inside elements that only arrange
content (`align`, `grid`, `stack`, `columns`, `pad`, `place`, `move`, `rotate`
and `scale`), without the arrangement. Typst on its own leaves that content out,
so the `typst` command line can give different HTML.

### Markdown

The output is GitHub-flavored Markdown. It is made from the result of Typst's
HTML export, so templates, show rules, includes, scripts, numbering, references
and citations have already been applied. (The
[inv-cmarker](https://typst.app/universe/package/inv-cmarker) package was
considered. Its version 0.1.0 converts unprocessed content and drops math,
tables, figures, footnotes and citations.)

- Headings, emphasis, lists, links, quotes, code, tables, footnotes, the outline
  and the bibliography become Markdown. Without a `#title()`, top-level headings
  become `#`.
- **Math** becomes LaTeX between `$` or `$$`, converted by TypstView from Typst's
  MathML. Common notation is covered; check unusual layouts. Equation numbers are
  not written, and some things, such as `overline`, are dropped by Typst.
- **Images** embedded in the document are saved to a `name_files` folder beside
  `name.md`. The app asks before replacing a different image there. Old images
  are not deleted.
- Underline, highlight, subscript, superscript and link targets use inline HTML.
- Merged table cells are split. Colours, fonts and layout are lost.
- Footnotes, `$` math and tables are extensions to Markdown: GitHub supports
  them, but some other viewers do not.

## Editing help

- **Autocomplete and hover help** from Typst's IDE library (`typst-ide`):
  functions, parameters, symbols, fonts, labels and files next to the document.
  Suggestions appear as you type; Ctrl+Space also asks for them. Package names
  are not suggested. Label suggestions come from the last successful compile.
- **Format bar** (and a Format menu on macOS): bold, italic, underline,
  strikethrough, highlight, text color, subscript, superscript, inline code, headings,
  bullet, numbered and term lists, block quote, code block and comment.
- **Text color:** the **A** button (Format → Text Color… on macOS) offers
  Typst's named colors, a custom color, and *Remove color*. It writes
  `#text(fill: red)[..]`; recoloring replaces that call. Only calls that set
  the color alone are changed or removed. To color an equation, select all of
  it, including the `$` signs.
- **Insert menu:** the visual editors below, a searchable symbol picker, and
  snippets (page break, page setup, text and paragraph settings, numbering,
  columns, centred block, line, definition, date).
- **Markdown:** *Paste Markdown as Typst* converts the clipboard, and *Convert
  selection from Markdown* converts text already in the document. An ordinary
  paste is never changed. Footnotes become Typst footnotes when their text is
  included, LaTeX math appears as written (set as code), front matter and HTML
  comments are left out, and `sub`, `sup`, `mark`, `img`, `br` and colored
  `span` tags are converted as [in Markdown files](#html). Other inline HTML tags are dropped
  (their text stays), and other HTML blocks are kept as code blocks.

## Visual editors

*Insert* opens an empty form. **Edit at Cursor** (Mod+.) reads the innermost
supported construct at the cursor into the same form and writes it back.

| Editor | What the form covers |
|---|---|
| Equation | Typst math with symbol buttons, a live rendered preview, display or inline, label. The preview uses the document's top-level `#let` and `#import` lines. It is not a WYSIWYG formula editor: you edit Typst source. |
| Table and grid | Cells, header rows, column widths, adding and removing rows and columns, pasting cells from a spreadsheet |
| Figure and image | Image file and width, or other content; caption and label |
| Link | Address or label, and text |
| Citations and bibliography | List and filter entries, cite one, add entries to a `.bib` file; separately, the `#bibliography(..)` line itself |
| Quote, code, footnote, outline | Their text and main options |

**What editing does to your source:**

- Named arguments without a form field, such as `align:` or `stroke:`, are
  written back unchanged. The form lists them.
- The construct you apply is reformatted in a standard layout. The rest of the
  document is not touched.
- A construct the form cannot represent in full is left alone, with the reason
  shown. Examples: tables using `table.cell`, `table.hline` or `table.footer`,
  computed columns, spread arguments, or comments that would be lost.
- A field that would spill into the rest of the document, such as one with an
  unbalanced bracket, is rejected before anything changes.
- Adding a bibliography entry only appends to the file. Existing entries,
  comments and formatting stay as they were. `.yml` files can be read and cited
  but not added to.
- Citing in a document with no bibliography adds one at the end. It only looks at
  the open file, so check for a duplicate if another file already has one.

## Why this stack

| Part | Choice | Reason |
|---|---|---|
| Shell | [Tauri 2](https://tauri.app) | One codebase for macOS, Windows and Linux. It uses the system web view, so the app is much smaller than a bundled-browser one. On macOS, Apple's Command Line Tools are enough; full Xcode is not needed. |
| Editor | [CodeMirror 6](https://codemirror.net) | Mature wrapping, input-method, undo, search and error-marker support. |
| UI code | TypeScript and Vite, no UI framework | The UI is small. |
| Compiler | Typst 0.15.1 **linked in as Rust crates** | No `typst` binary to ship or find per platform. Unsaved text compiles from memory while relative includes and images still resolve. Errors arrive as structured data, and recompiles are incremental. |

The main trade-off of linking the compiler is that upgrading Typst means
rebuilding the app. TypstEdit can instead swap its compiler binary.

## Build and run

### Requirements

All platforms: [Rust](https://rustup.rs) 1.92 or newer (tested with 1.99.1) and
[Node.js](https://nodejs.org) with npm (tested with Node 26.5; building needs
Node 20.19+ or 22.12+, and the tests need 22.18+ or 23.6+).

- **macOS:** `xcode-select --install` (Command Line Tools).
- **Windows:** Microsoft C++ Build Tools ("Desktop development with C++") and the
  WebView2 runtime (already part of Windows 11).
- **Linux (Debian/Ubuntu):**

  ```bash
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
  ```

  For other distributions see the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

### Commands

Install the JavaScript dependencies once:

```bash
npm install
```

Run in development mode (the first Rust build takes a few minutes):

```bash
npm run app
```

Open a file at startup:

```bash
npm run app -- -- -- samples/demo.typ
```

Run the tests (formatting commands with Node, everything else with Rust):

```bash
npm test
```

Type-check and build only the frontend:

```bash
npm run build
```

Build installers for the platform you are on:

```bash
npm run bundle
```

Output goes to `src-tauri/target/release/bundle/`. To build only the macOS `.app`:

```bash
npm run bundle -- --bundles app
```

Tauri does not generally cross-compile, so build each platform's package on that
platform (or on a CI runner for it). The builds are not code-signed or notarized;
other people's machines will warn about or block them.

## Continuous integration

[`.github/workflows/ci.yml`](.github/workflows/ci.yml) type-checks the frontend,
runs the Rust tests and builds installers with GitHub Actions on four targets:

| Job | Runner | Installers |
|---|---|---|
| `macos-arm64` | `macos-latest` | `.dmg` |
| `macos-x64` | `macos-26-intel` | `.dmg` |
| `windows-x64` | `windows-latest` | `.exe` (NSIS), `.msi` |
| `linux-x64` | `ubuntu-22.04` | `.deb`, `.rpm`, `.AppImage` |

All four jobs passed for the commit "Add editing help and visual editors".
Changes made after that commit have not been through CI until they are pushed.
It runs on pushes to `main`, on pull requests, and on demand from the Actions tab;
change the branch name in the file if yours differs. Installers are attached to
each run as artifacts, unsigned. Private repositories use up Actions minutes,
and macOS and Windows minutes cost more than Linux ones.

The Windows job also attaches `typstview.exe` by itself, as
`TypstView-windows-x64-portable`. It runs without installing, but needs the
WebView2 runtime (part of Windows 11), and keeps its settings and recovery copies
in your user profile, not beside the program.

A passing job shows that the code compiles, tests pass and installers are
produced. It does not launch the app, so the interface still needs checking by
hand on each platform.

## Keyboard shortcuts

`Mod` is Cmd on macOS and Ctrl on Windows and Linux.

| Action | Keys |
|---|---|
| New / Open / Save / Save As | Mod+N / Mod+O / Mod+S / Mod+Shift+S |
| New project | Mod+Shift+N |
| Close tab / Quit | Mod+W / Mod+Q |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Next / previous tab, also | Cmd+Shift+] / [ on macOS; Ctrl+PageDown / PageUp elsewhere |
| Export PDF | Mod+E |
| Run or stop R code | Mod+Shift+K |
| Editor only / Split / Preview only | Mod+1 / Mod+2 / Mod+3 |
| Toggle line wrapping | Alt/Option+Z |
| Zoom in / out / fit | Mod+= / Mod+- / Mod+0 |
| Find and replace | Mod+F |
| Edit at cursor | Mod+. |
| Autocomplete | Ctrl+Space |
| Bold / Italic / Underline / Strikethrough | Mod+B / Mod+I / Mod+U / Mod+Shift+X |
| Heading 1–4 / plain text | Mod+Alt+1–4 / Mod+Alt+0 |
| Bullet list / Numbered list | Mod+Shift+8 / Mod+Shift+7 |
| Toggle comment | Mod+/ |
| Insert equation / link | Mod+Shift+M / Mod+K |
| Paste Markdown as Typst | Mod+Shift+V |

## How files and packages resolve

- The folder containing the open document is the Typst project root. Includes,
  images and data files must be inside it. An unsaved document cannot refer to
  files on disk.
- Only the document in the editor comes from memory. Other files are read from
  disk at each compile. After changing one in another program, return to the
  TypstView window to refresh the preview.
- Fonts come from the system, plus the fonts bundled with Typst.
- `@preview/...` packages are downloaded from Typst Universe on first use and
  cached where the Typst CLI caches them. This needs network access.

## Test status

Checked on macOS 26.7.3, arm64, with only the Command Line Tools installed.

- **Automated:** 67 Rust tests (the math tests download mitex the first time)
  cover compiling and PDF output, PNG, SVG, HTML and
  Markdown export (including math as LaTeX), page file naming, project creation (including `git init`), error positions,
  highlighting, file writing, autocomplete, hover and symbols, reading and
  rewriting every construct (including refusal of those it cannot keep),
  Markdown conversion and bibliography files. 20 Node tests cover the formatting
  commands, tab names and what is remembered between launches. The dialogs have no automated tests.
- **Real app (development and packaged `.app`):** launching with a file,
  highlighting, line wrapping, preview rendering including an included file, and
  the display of a compile error.
- **Real UI and real compiler, in a browser with a simulated desktop shell**
  (a temporary harness, not kept in the repository): typing with live preview,
  wrap toggle, zoom, layouts, jump to error, new/open/save/save as logic and
  their prompts, the overwrite warning, CRLF/BOM preservation, the close prompt,
  draft recovery and dark appearance. Native dialogs and file access were faked
  there, and it ran in the Browser pane's engine, not the system web view.
- **Editing help and visual editors:** exercised in the browser harness,
  including real bibliography files. In the packaged app, a temporary self-test
  confirmed that the new commands answer (autocomplete, hover, symbols, construct
  reading and writing, Markdown, bibliography, clipboard access) and that the
  equation dialog opens with its preview and a sensible layout. That check was
  made by measurement: the screen was locked, so **the new interface has not been
  seen in the real app window**, or used there with a keyboard and mouse. The new
  macOS menus and the image file picker are unchecked.
- **Text color:** one Node test, plus a try in the browser harness with the real
  compiler (apply, custom color, remove, a whole equation, and the refusal
  inside one). Not tried in the real app window, including its color picker.
- **Projects and PNG, SVG and HTML export:** exercised in the browser harness
  with the real backend. In the packaged app, a temporary self-test created a
  project with a Git repository and exported it in all four formats. The new
  toolbar items, menu items and folder and save dialogs have not been tried by
  hand in the real app. Project creation without Git installed, and on Windows,
  is untested.
- **Tabs:** exercised in the browser harness with the real compiler: switching
  (including each tab's undo history, cursor, scroll positions and last good
  preview), closing and quitting with each answer, saving onto a file open in
  another tab, reloading after outside changes, restoring and discarding after a
  reload, and a failed startup. In a packaged build with a separate app ID, a
  temporary self-test opened files, switched, reloaded, made and closed a tab,
  and found its tabs again on a second launch. The tab bar has not been seen or
  clicked in the real app window, and the new shortcuts and menu items have not
  been pressed there. Multi-file open and drag and drop are untried with the real
  system.
- **Markdown export:** besides the automated tests, a temporary self-test in a
  packaged build exported the sample document and one using many features,
  including an image, and checked the prompt before replacing a changed image.
  The output has not been checked in a Markdown viewer or LaTeX renderer, and the
  menu item and save dialog have not been tried by hand.
- **Markdown files:** exercised in the browser harness with the real compiler:
  highlighting, preview, commands, shortcuts and list continuation, grayed out
  controls, switching between Markdown and Typst tabs, and saving under the other
  kind of name. In a packaged build with a separate app ID, a temporary
  self-test confirmed the preview with a local image, bold, PDF, PNG and SVG
  export, refusal of HTML export, and which macOS menu items are disabled and
  enabled again. Not tried by hand in the real app window, including whether
  shortcuts of disabled menu items behave there as in the browser.
- **LaTeX math:** automated tests cover typesetting, a bad equation beside good
  ones, and what hidden code can load. In a packaged build with a separate app ID,
  a temporary self-test previewed and exported a file of equations, and one made
  by Markdown export from Typst math; the rendered pages were inspected. mitex was
  already downloaded by then. Behavior while offline has not been tried.
- **Typst math in Markdown:** automated tests cover the syntax guess, the front
  matter setting, mistakes, and what hidden code can load. A packaged self-test
  exported a file mixing both syntaxes, and the rendered page was inspected.
- **GitHub Markdown export:** automated tests, and a temporary self-test in a
  packaged build that exported a file using code, tables, lists and math. The
  result has not been viewed on GitHub, and the menu item and save dialog have
  not been tried by hand.
- **R Markdown:** automated tests, one of which (`cargo test -- --ignored`,
  needing R and `knitr`) runs real code, checked on macOS with R 4.4.2 and
  knitr 1.51. CI does not run that one. The **Run R** button and menu item have
  not been tried in the real app window, and R has not been tried on Windows or
  Linux.
- **Not yet checked by hand in the real app:** native file and message dialogs,
  the macOS menu and shortcuts, the close and quit prompt, drag and drop, saving
  and PDF export through the UI, package download, and installing from the
  `.dmg` (it builds on this Mac and passes `hdiutil verify`).
- **Never launched:** Windows, Linux and Intel Macs. CI has built and tested the
  app, including the editing help and visual editors (see
  [Continuous integration](#continuous-integration)), but nobody has run it on
  them. The code has no macOS-only logic apart from the menu bar, but
  expect to fix things on first contact, particularly in shortcuts, dialogs and
  web view rendering.

## Known limitations

- One window. Running two copies at once is not supported because they share the
  remembered tabs and recovery copies.
- The preview follows the tab in front; there is no way to keep it on a main file
  while editing another. Two spellings of one path (for example through a link)
  open two tabs.
- Quitting from the Dock or logging out on macOS may skip the unsaved-changes
  prompt; the text is offered for recovery at the next launch. Recovery copies
  are written about every half second, and very large unsaved documents may not
  fit.
- Links in the preview are not clickable.
- The formatting commands, apart from text color, do not check whether the cursor is in math or code.
- The whole document is re-highlighted on each change, which may be slow for very
  large files.
- HTML and Markdown export depend on Typst's HTML export, which is experimental.
- No file association: double-clicking a `.typ` file does not open it here.

## Possible later work

Features TypstEdit has that this version leaves out:

- **More editing:** automatic Markdown conversion on ordinary paste, WYSIWYG
  equation editing, merged table cells and cell styling, and TypstEdit's other
  pickers and editors (layout, external data, foundation items and more).
- **Projects:** file sidebar, multiple windows, a chosen project root and main
  file, find in project, outline, recent files and welcome screen,
  a choice of project templates, notebooks, backups.
- **Git:** the source control panel.
- **Import and export:** PDF and LyX import; "Standard Typst" export; choosing which pages to export.
- **Calculator:** calculator mode and calculations and plots inside documents.
- **AI:** autocomplete, prompt and rewrite, the chat panel, skills, MCP,
  semantic search, the MCP server and CLI.
- **Other files and tools:** highlighting for non-Typst code and data files,
  Python terminal.
- **Settings:** themes, fonts and font folders, colour-blindness modes,
  horizontal split, package manager, compiler updates.

Not tied to TypstEdit but worth doing next: jumping between preview and source,
and code signing.

## Layout

```
.github/workflows/   CI: tests and installers for each platform
src/                 frontend: main.ts (app), documents.ts (tabs and session),
                     markdown-format.ts, editor.ts, preview.ts, assist.ts
                     (autocomplete), insert.ts, forms.ts, dialog.ts, format.ts,
                     export.ts, project.ts
src-tauri/src/       engine.rs (Typst), ide.rs, constructs.rs (visual editor model),
                     markdown.rs, front_matter.rs, html_tags.rs and css_color.rs (reading Markdown), github.rs, to_markdown.rs, latex.rs and
                     html_rules.rs (export), bibliography.rs, export.rs, project.rs,
                     files.rs, lib.rs, menu.rs
samples/             a small multi-file example document
app-icon.svg         icon source; regenerate with `npx tauri icon app-icon.svg`
```
