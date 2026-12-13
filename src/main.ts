// Application wiring: documents, files, compile loop, layout and shortcuts.
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { message, open, save } from "@tauri-apps/plugin-dialog";
import { keymap } from "@codemirror/view";
import { Prec } from "@codemirror/state";
import { typstAssist } from "./assist";
import { backend, Diagnostic } from "./backend";
import { isDialogOpen } from "./dialog";
import {
  baseName,
  buildSession,
  type DocumentState,
  fromDisk,
  isMarkdown,
  isRMarkdown,
  type Named,
  nameOf,
  nextUntitled,
  parseSession,
  tabLabels,
  toDisk,
  TYPST_ONLY_ACTIONS,
  unavailableFor,
} from "./documents";
import { Editor, type EditorSnapshot } from "./editor";
import { exportAs, type ExportKind } from "./export";
import { insertCommands, SNIPPETS } from "./insert";
import { Preview, type PreviewSnapshot } from "./preview";
import { newProjectDialog } from "./project";
import { coalesce } from "./schedule";
import { WELCOME } from "./welcome";

const isMac = navigator.platform.startsWith("Mac");
const appWindow = getCurrentWindow();

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const panes = $("panes");
const problems = $("problems");
const problemList = $("problem-list");
const compileStatus = $("compile-status");

// ---------------------------------------------------------------- Tabs

interface Tab extends Named {
  state: DocumentState;
  /** Where the editor and preview were left; stale while the tab is in front. */
  editor: EditorSnapshot;
  preview: PreviewSnapshot | null;
}

/** The tab in front. Until startup finishes, a placeholder outside `tabs`. */
let active: Tab;
let tabs: Tab[] = [];
/** Bumped whenever another document comes forward, so late results are dropped. */
let generation = 0;

const textOf = (tab: Tab) => (tab === active ? editor.text : tab.editor.state.doc.toString());
const isDirty = (tab: Tab = active) => textOf(tab) !== tab.state.savedText;
const displayName = () => nameOf(active);
const documentPath = () => active.state.path;
/** Untitled with nothing typed: opening a file may take its place. */
const isBlank = (tab: Tab) => tab.path === null && !isDirty(tab);

function makeTab(state: DocumentState, text: string): Tab {
  return {
    path: state.path,
    untitled: state.path === null ? nextUntitled(tabs) : 0,
    state,
    editor: editor.create(text),
    preview: null,
  };
}

let shownTitle = "";
function updateTitle() {
  const title = `${isDirty() ? "● " : ""}${displayName()}`;
  renderTabs();
  if (title === shownTitle) return;
  shownTitle = title;
  $("filename").textContent = title;
  $("filename").title = active.state.path ?? "Not saved yet";
  void appWindow.setTitle(`${title} — TypstView`);
}

let shownTabs = "";
function renderTabs() {
  const labels = tabLabels(tabs);
  const shown = tabs.map((tab, i) => ({
    tab,
    label: labels[i],
    dirty: isDirty(tab),
    front: tab === active,
  }));
  // This runs on every keystroke, so only rebuild when something shows.
  const signature = JSON.stringify(shown.map((t) => [t.label, t.tab.path, t.dirty, t.front]));
  if (signature === shownTabs) return;
  shownTabs = signature;

  let front: HTMLElement | undefined;
  $("tabs").replaceChildren(
    ...shown.map(({ tab, label, dirty, front: isFront }) => {
      const item = document.createElement("div");
      item.className = "tab";
      item.dataset.dirty = String(dirty);
      const select = document.createElement("button");
      select.className = "tab-name";
      select.role = "tab";
      select.ariaSelected = String(isFront);
      select.title = tab.path ?? "Not saved yet";
      select.textContent = `${dirty ? "● " : ""}${label}`;
      select.onclick = () => void switchTo(tab);
      const close = document.createElement("button");
      close.className = "tab-close";
      close.textContent = "×";
      close.title = "Close tab";
      close.ariaLabel = `Close ${label}`;
      close.onclick = () => requestClose(tab);
      // A middle click closes, as in browsers.
      item.onauxclick = (event) => {
        if (event.button === 1) requestClose(tab);
      };
      item.onmousedown = (event) => {
        if (event.button === 1) event.preventDefault();
      };
      item.append(select, close);
      if (isFront) front = item;
      return item;
    }),
  );
  front?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

// ---------------------------------------------------------------- Editor and preview

const settings = {
  get: (key: string) => localStorage.getItem(`setting.${key}`),
  set: (key: string, value: string) => localStorage.setItem(`setting.${key}`, value),
};

let wrap = settings.get("wrap") !== "off";

const insert = insertCommands({
  editor: () => editor,
  documentPath,
  isMarkdown: () => isMarkdown(documentPath()),
  notify: (text, isError) => notify(text, isError),
  recompile: () => requestCompile(),
  save: saveDocument,
  exclusive,
});

const editor: Editor = new Editor($("editor"), wrap, {
  extensions: [Prec.high(keymap.of(insert.keymap)), insert.pastePictures],
  typstExtensions: [typstAssist(documentPath)],
  onChange: () => {
    updateTitle();
    requestHighlight();
    requestCompile();
    requestSession();
  },
  onCursor: (line, column) => {
    $("cursor-position").textContent = `Ln ${line}, Col ${column}`;
  },
});

const preview = new Preview(
  $("preview"),
  $("pages"),
  (label) => {
    $("zoom-label").textContent = label;
  },
  (url) => backend.openLink(url).catch((error) => notify(String(error), true)),
);

let highlightClasses: string[] = [];

const requestHighlight = coalesce(async () => {
  // Markdown is highlighted by the editor itself.
  if (isMarkdown(documentPath())) return;
  const doc = editor.view.state.doc;
  const spans = await backend.highlight(doc.toString());
  // If the text moved on, a newer run is already queued.
  if (editor.view.state.doc === doc) editor.applyHighlights(spans, highlightClasses);
}, 0);

const requestCompile = coalesce(async () => {
  const doc = editor.view.state.doc;
  const started = generation;
  const startTime = performance.now();
  compileStatus.dataset.busy = "true";
  try {
    const output = await backend.compile(active.state.path, doc.toString(), preview.hashes);
    if (started !== generation) return;
    if (output.pages) preview.render(output.pages);
    preview.setStale(!output.pages);
    // Offsets are only right for the text that was compiled.
    if (editor.view.state.doc === doc) editor.showDiagnostics(output.diagnostics);
    showProblems(output.diagnostics, performance.now() - startTime);
  } catch (error) {
    if (started !== generation) return;
    compileStatus.textContent = "Compiler failed";
    compileStatus.dataset.state = "error";
    notify(String(error), true);
  } finally {
    delete compileStatus.dataset.busy;
  }
}, 120);

// ---------------------------------------------------------------- Problems and status

/** The panel opens by itself for errors unless the user closed it. */
let panelDismissed = false;
let panelPinned = false;

function showProblems(diagnostics: Diagnostic[], elapsed: number) {
  const errors = diagnostics.filter((d) => d.severity === "error").length;
  const warnings = diagnostics.length - errors;
  const count = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

  compileStatus.dataset.state = errors ? "error" : warnings ? "warning" : "ok";
  compileStatus.textContent = errors
    ? `✖ ${count(errors, "error")}${warnings ? `, ${count(warnings, "warning")}` : ""}`
    : warnings
      ? `⚠ ${count(warnings, "warning")}`
      : `✓ Compiled in ${Math.round(elapsed)} ms`;
  $("page-count").textContent = preview.pageCount ? count(preview.pageCount, "page") : "";

  problemList.replaceChildren(
    ...diagnostics.map((d) => {
      const row = document.createElement("li");
      const button = document.createElement("button");
      button.className = d.severity;
      const where = d.line === null ? "" : `${d.line}:${d.column}`;
      const place = d.file ? `${d.file}${where && `:${where}`}` : where && `Line ${where}`;
      for (const [name, text] of [
        ["place", place],
        ["text", d.message],
        ["hint", d.hints.map((h) => `Hint: ${h}`).join("  ")],
      ]) {
        if (!text) continue;
        const span = document.createElement("span");
        span.className = name;
        span.textContent = text;
        button.append(span);
      }
      button.disabled = d.from === null;
      button.onclick = () => {
        if (panes.dataset.view === "preview") setView("split");
        editor.jumpTo(d.from!);
      };
      row.append(button);
      return row;
    }),
  );

  if (!errors) panelDismissed = false;
  problems.hidden = diagnostics.length === 0 || !(panelPinned || (errors > 0 && !panelDismissed));
}

compileStatus.onclick = () => {
  if (!problemList.childElementCount) return;
  const show = problems.hidden !== false;
  problems.hidden = !show;
  panelPinned = show;
  panelDismissed = !show;
};

let messageTimer: number | undefined;
function notify(text: string, isError = false) {
  const target = $("message");
  target.textContent = text;
  target.title = text;
  target.classList.toggle("error", isError);
  clearTimeout(messageTimer);
  messageTimer = window.setTimeout(() => (target.textContent = ""), isError ? 12000 : 4000);
}

async function showError(title: string, error: unknown) {
  await message(String(error), { title, kind: "error" });
}

// ---------------------------------------------------------------- Session

// The open tabs and any unsaved text are kept in local storage, so a crash, a
// forced quit or a logout does not lose them.
const SESSION_KEY = "session";
/** The single recovery copy of versions without tabs. */
const OLD_DRAFT_KEY = "draft";

/** Nothing is written before the last session is read, or once closing. */
let recording = false;

function writeSession() {
  if (!recording) return;
  const open = tabs.map((tab) => ({ state: tab.state, text: textOf(tab) }));
  try {
    localStorage.setItem(SESSION_KEY, JSON.stringify(buildSession(open, tabs.indexOf(active))));
  } catch {
    notify("Documents too large to keep a recovery copy", true);
  }
}

const requestSession = coalesce(async () => writeSession(), 500);

// ---------------------------------------------------------------- Tab actions

/** Bring a tab to the front, whatever was there before. */
function display(tab: Tab) {
  active = tab;
  generation++;
  editor.show(tab.editor, isMarkdown(tab.state.path));
  preview.attach(tab.preview);
  tab.preview = null;
  problemList.replaceChildren();
  problems.hidden = true;
  compileStatus.textContent = "Compiling…";
  delete compileStatus.dataset.state;
  $("page-count").textContent = "";
  shownTitle = "";
  updateTitle();
  showAvailable();
  writeSession();
  requestHighlight();
  requestCompile();
}

function activate(tab: Tab) {
  if (tab === active) return;
  active.editor = editor.snapshot();
  active.preview = preview.detach();
  display(tab);
}

/** A file may have changed while its tab was out of sight. */
async function reloadIfUnedited(tab: Tab) {
  const { path, diskText } = tab.state;
  if (!path || isDirty(tab)) return;
  const raw = await backend.readFile(path).catch(() => null);
  // Look again: reading took a moment.
  if (raw === null || raw === diskText || tab !== active || isDirty(tab)) return;
  const { state, text } = fromDisk(path, raw);
  tab.state = state;
  editor.replaceText(text);
  updateTitle();
  writeSession();
  notify(`Reloaded ${baseName(path)}, which changed on disk`);
}

/** A switch the user asked for; not while a window is waiting for an answer. */
async function switchTo(tab: Tab) {
  if (busy || isDialogOpen()) return;
  activate(tab);
  editor.view.focus();
  await reloadIfUnedited(tab);
}

function switchBy(step: number) {
  const next = tabs[(tabs.indexOf(active) + step + tabs.length) % tabs.length];
  if (next) void switchTo(next);
}

function addTab(tab: Tab) {
  // Beside the tab in front, so related files stay together.
  tabs.splice(tabs.indexOf(active) + 1, 0, tab);
  activate(tab);
}

/** Forget a tab without asking. There is always at least one left. */
function removeTab(tab: Tab) {
  const index = tabs.indexOf(tab);
  if (index < 0) return;
  tabs.splice(index, 1);
  if (tab !== active) {
    if (tab.preview) preview.dispose(tab.preview);
    updateTitle();
    return writeSession();
  }
  let next = tabs[index] ?? tabs[index - 1];
  if (!next) tabs.push((next = makeTab(fromDisk(null, "").state, "")));
  // `display` frees the pages still on screen.
  display(next);
}

async function closeTab(tab: Tab) {
  if (isDirty(tab)) {
    activate(tab);
    if (!(await confirmDiscard())) return;
  }
  removeTab(tab);
}

function requestClose(tab: Tab) {
  if (isDialogOpen()) return;
  // Closing an empty window's only tab closes the window.
  if (tabs.length === 1 && isBlank(tab)) return void appWindow.close();
  void exclusive(() => closeTab(tab));
}

// ---------------------------------------------------------------- File actions

/** Ask what to do with the front tab's changes. `false` means keep it. */
async function confirmDiscard(): Promise<boolean> {
  if (!isDirty()) return true;
  const buttons = { yes: "Save", no: "Don't Save", cancel: "Cancel" };
  const answer = await message(`Save the changes to ${displayName()}?`, {
    title: "Unsaved changes",
    kind: "warning",
    buttons,
  });
  if (answer === buttons.yes || answer === "Yes") return saveDocument();
  return answer === buttons.no || answer === "No";
}

const MARKDOWN_FILTER = { name: "Markdown", extensions: ["md", "markdown"] };
const RMARKDOWN_FILTER = { name: "R Markdown", extensions: ["Rmd", "rmd"] };

const TYPST_FILTERS = [
  { name: "Typst", extensions: ["typ"] },
  { name: "Text files", extensions: ["typ", "txt", "md", "Rmd", "rmd", "bib", "yml", "yaml", "toml", "json", "csv"] },
  { name: "All files", extensions: ["*"] },
];

/** Open a file in a tab, or come back to the tab that already has it. */
async function openPath(path: string) {
  const existing = tabs.find((tab) => tab.path === path);
  if (existing) {
    activate(existing);
    return reloadIfUnedited(existing);
  }
  let loaded;
  try {
    loaded = fromDisk(path, await backend.readFile(path));
  } catch (error) {
    return showError("Could not open the file", error);
  }
  const replaced = active && isBlank(active) ? active : null;
  addTab(makeTab(loaded.state, loaded.text));
  if (replaced) removeTab(replaced);
}

function newDocument() {
  addTab(makeTab(fromDisk(null, "").state, ""));
}

async function openPaths(paths: string[]) {
  for (const path of paths) await openPath(path);
}

async function openDocuments() {
  const chosen = await open({ filters: TYPST_FILTERS, multiple: true, directory: false });
  if (chosen) await openPaths(chosen);
}

async function saveDocument(): Promise<boolean> {
  const { path, diskText } = active.state;
  if (!path) return saveDocumentAs();
  if (diskText !== null) {
    // A missing file is fine: saving recreates it.
    const onDisk = await backend.readFile(path).catch(() => null);
    if (onDisk !== null && onDisk !== diskText) {
      const buttons = { ok: "Overwrite", cancel: "Cancel" };
      const answer = await message(
        `${displayName()} was changed by another program. Overwrite it with your version?`,
        { title: "File changed on disk", kind: "warning", buttons },
      );
      if (answer !== buttons.ok && answer !== "Ok") return false;
    }
  }
  return writeTo(path);
}

async function saveDocumentAs(): Promise<boolean> {
  const path = await save({
    // The first filter decides the extension a bare name gets.
    filters: isRMarkdown(documentPath())
      ? [RMARKDOWN_FILTER, ...TYPST_FILTERS]
      : isMarkdown(documentPath())
        ? [MARKDOWN_FILTER, ...TYPST_FILTERS]
        : TYPST_FILTERS,
    defaultPath: active.state.path ?? "untitled.typ",
  });
  return path ? writeTo(path) : false;
}

async function writeTo(path: string): Promise<boolean> {
  const tab = active;
  const other = tabs.find((t) => t !== tab && t.path === path);
  if (other) {
    // Two tabs on one file would overwrite each other's work.
    await showError(
      "Could not save the file",
      `${baseName(path)} is open in another tab. Close that tab first, or choose another name.`,
    );
    return false;
  }
  const text = editor.text;
  const raw = toDisk(text, tab.state);
  try {
    await backend.writeFile(path, raw);
  } catch (error) {
    await showError("Could not save the file", error);
    return false;
  }
  const moved = tab.path !== path;
  const wasMarkdown = isMarkdown(tab.path);
  const wasRMarkdown = isRMarkdown(tab.path);
  Object.assign(tab.state, { path, savedText: text, diskText: raw });
  Object.assign(tab, { path, untitled: 0 });
  shownTitle = "";
  updateTitle();
  writeSession();
  notify(`Saved ${baseName(path)}`);
  if (wasMarkdown !== isMarkdown(path)) {
    editor.setMarkdown(isMarkdown(path));
    requestHighlight();
  }
  if (wasMarkdown !== isMarkdown(path) || wasRMarkdown !== isRMarkdown(path)) {
    showAvailable();
  }
  if (moved) {
    // Relative includes and images now resolve against the new folder.
    generation++;
    requestCompile();
  }
  return true;
}

function exportDocument(kind: ExportKind) {
  return exportAs(kind, {
    documentPath,
    documentText: () => editor.text,
    notify,
  });
}

async function newProject() {
  // Suggest the folder used last time.
  const created = await newProjectDialog(settings.get("projectFolder") ?? "", (folder) =>
    settings.set("projectFolder", folder),
  );
  if (!created) return;
  await openPath(created.main);
  if (created.warning) await showError("Git was not set up", created.warning);
}

/** Before the window closes, ask about every tab with unsaved changes. */
async function confirmQuit(): Promise<boolean> {
  for (const tab of tabs.filter((t) => isDirty(t))) {
    activate(tab);
    if (!(await confirmDiscard())) return false;
  }
  return true;
}

/** Remember the tabs for next time, without the changes just discarded. */
function writeFinalSession() {
  const saved = tabs.map((tab) => ({ state: tab.state, text: tab.state.savedText }));
  recording = false;
  localStorage.setItem(SESSION_KEY, JSON.stringify(buildSession(saved, tabs.indexOf(active))));
}

// ---------------------------------------------------------------- Layout

type View = "editor" | "split" | "preview";

function setView(view: View) {
  panes.dataset.view = view;
  settings.set("view", view);
  for (const button of document.querySelectorAll<HTMLElement>('[data-action^="view-"]')) {
    button.setAttribute("aria-pressed", String(button.dataset.action === `view-${view}`));
  }
  if (view !== "preview") editor.view.requestMeasure();
}

function setWrap(next: boolean) {
  wrap = next;
  settings.set("wrap", next ? "on" : "off");
  editor.setWrap(next);
  $("wrap-button").setAttribute("aria-pressed", String(next));
}

function setSplit(fraction: number) {
  const clamped = Math.min(0.8, Math.max(0.2, fraction));
  panes.style.setProperty("--split", `${(clamped * 100).toFixed(2)}%`);
  settings.set("split", String(clamped));
}

$("divider").addEventListener("pointerdown", (down) => {
  const divider = down.currentTarget as HTMLElement;
  divider.setPointerCapture(down.pointerId);
  const move = (event: PointerEvent) => {
    const box = panes.getBoundingClientRect();
    setSplit((event.clientX - box.left) / box.width);
  };
  const stop = () => divider.removeEventListener("pointermove", move);
  divider.addEventListener("pointermove", move);
  divider.addEventListener("lostpointercapture", stop, { once: true });
});

// ---------------------------------------------------------------- Availability

let shownKind: string | null = null;

/** Gray out what the front tab's kind of file cannot do. */
function showAvailable() {
  const path = documentPath();
  const markdown = isMarkdown(path);
  const kind = isRMarkdown(path) ? "rmarkdown" : markdown ? "markdown" : "typst";
  if (kind === shownKind) return;
  shownKind = kind;
  $("run-r").hidden = kind !== "rmarkdown";
  const disabled: string[] = [];
  const controls = document.querySelectorAll<HTMLButtonElement | HTMLOptionElement>(
    "button[data-action], select.menu option[value]",
  );
  for (const control of controls) {
    const action = control.dataset.action ?? control.value;
    const off = unavailableFor(path, action);
    control.disabled = off;
    control.dataset.title ??= control.title;
    control.title = off ? "Not available in this kind of file" : control.dataset.title;
    if (off) disabled.push(action);
  }
  // The macOS menu bar has the same commands.
  // It is not among the controls when the menu bar alone has it.
  const off = [...(markdown ? TYPST_ONLY_ACTIONS : []), ...disabled];
  backend.setMenuDisabled(off).catch((error) => {
    notify(`Could not update the menus: ${error}`, true);
  });
}

// ---------------------------------------------------------------- R

let runningR = false;

/** Run the front file's R code, or stop the run that is going. */
async function runR() {
  if (runningR) return backend.stopR();
  const path = documentPath();
  if (!path || !isRMarkdown(path)) return;
  runningR = true;
  $("run-r").textContent = "Stop R";
  notify("Running R…");
  // The message stays while R works.
  clearTimeout(messageTimer);
  try {
    const finished = await backend.runR(path, editor.text);
    notify(finished ? "R finished" : "R stopped");
  } catch (error) {
    notify("R was not run", true);
    await showError("Could not run R", error);
  } finally {
    runningR = false;
    $("run-r").textContent = "Run R";
    requestCompile();
  }
}

// ---------------------------------------------------------------- Commands

let busy = false;

/** Actions that open dialogs must not stack on top of each other. */
async function exclusive(task: () => Promise<unknown>) {
  if (busy) return;
  busy = true;
  try {
    await task();
  } finally {
    busy = false;
  }
}

const actions: Record<string, () => void> = {
  ...insert.actions,
  new: () => {
    if (!busy) newDocument();
  },
  "new-project": () => void exclusive(newProject),
  open: () => void exclusive(openDocuments),
  save: () => void exclusive(saveDocument),
  "save-as": () => void exclusive(saveDocumentAs),
  export: () => void exclusive(() => exportDocument("pdf")),
  "export-png": () => void exclusive(() => exportDocument("png")),
  "export-svg": () => void exclusive(() => exportDocument("svg")),
  "export-markdown": () => void exclusive(() => exportDocument("markdown")),
  "export-html": () => void exclusive(() => exportDocument("html")),
  close: () => void appWindow.close(),
  "run-r": () => void runR(),
  "close-tab": () => requestClose(active),
  "next-tab": () => switchBy(1),
  "previous-tab": () => switchBy(-1),
  wrap: () => setWrap(!wrap),
  "view-editor": () => setView("editor"),
  "view-split": () => setView("split"),
  "view-preview": () => setView("preview"),
  "zoom-in": () => preview.zoomBy(1),
  "zoom-out": () => preview.zoomBy(-1),
  "zoom-fit": () => preview.fit(),
};

/** While a window is open, only closing the app is allowed through. */
function perform(action: string) {
  if (action !== "close" && isDialogOpen()) return;
  if (unavailableFor(documentPath(), action)) {
    return notify("Not available in this kind of file");
  }
  actions[action]?.();
}

for (const button of document.querySelectorAll<HTMLElement>("[data-action]")) {
  button.onclick = () => perform(button.dataset.action!);
}

$("snippet-group").append(
  ...Object.entries(SNIPPETS).map(([name, [title]]) => new Option(title, `snippet-${name}`)),
);
// The drop-down menus run an action and go back to showing their name.
for (const menu of document.querySelectorAll<HTMLSelectElement>("select.menu")) {
  menu.onchange = () => {
    const action = menu.value;
    menu.selectedIndex = 0;
    perform(action);
  };
}

function shortcutFor(event: KeyboardEvent): string | null {
  if (event.altKey) {
    return !event.ctrlKey && !event.metaKey && event.code === "KeyZ" ? "wrap" : null;
  }
  if (!event.ctrlKey || event.metaKey) return null;
  const key = event.key.toLowerCase();
  if (event.shiftKey && key === "s") return "save-as";
  if (event.shiftKey && key === "n") return "new-project";
  if (event.shiftKey && key === "k") return "run-r";
  const plain: Record<string, string> = {
    n: "new",
    o: "open",
    s: "save",
    e: "export",
    q: "close",
    w: "close-tab",
    pagedown: "next-tab",
    pageup: "previous-tab",
    "1": "view-editor",
    "2": "view-split",
    "3": "view-preview",
    "=": "zoom-in",
    "+": "zoom-in",
    "-": "zoom-out",
    "0": "zoom-fit",
  };
  return plain[key] ?? null;
}

// On macOS the menu bar owns these shortcuts.
if (!isMac) {
  window.addEventListener(
    "keydown",
    (event) => {
      const action = shortcutFor(event);
      if (!action) return;
      event.preventDefault();
      event.stopPropagation();
      perform(action);
    },
    { capture: true },
  );
}

// Ctrl+Tab switches tabs on every platform. It is caught here, before the
// editor can treat it as Tab.
window.addEventListener(
  "keydown",
  (event) => {
    if (event.key !== "Tab" || !event.ctrlKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    event.stopPropagation();
    perform(event.shiftKey ? "previous-tab" : "next-tab");
  },
  { capture: true },
);

// ---------------------------------------------------------------- Startup

/** Reopen the last session's tabs, then any file named on the command line. */
async function restoreSession(requested: string | null) {
  const session = parseSession(
    localStorage.getItem(SESSION_KEY),
    localStorage.getItem(OLD_DRAFT_KEY),
    settings.get("lastFile"),
  );
  const firstLaunch = [SESSION_KEY, OLD_DRAFT_KEY, "setting.lastFile"].every(
    (key) => localStorage.getItem(key) === null,
  );

  let restore = true;
  const unsaved = session.tabs.flatMap((t) => (t.draft ? [t.path] : []));
  if (unsaved.length) {
    const buttons = { yes: "Restore", no: "Discard", cancel: "Cancel" };
    const names = unsaved.map((p) => (p ? baseName(p) : "an untitled document"));
    const answer = await message(`Restore unsaved changes to ${names.join(", ")}?`, {
      title: "Recovered documents",
      buttons,
    });
    // Only an explicit "Discard" throws the text away; Escape restores it.
    restore = answer !== buttons.no && answer !== "No";
  }

  let front: Tab | undefined;
  for (const [i, saved] of session.tabs.entries()) {
    let tab: Tab | undefined;
    if (saved.draft && restore) {
      const { text, ...state } = saved.draft;
      tab = makeTab(state, text);
    } else if (saved.path) {
      // A file that has since gone is left out.
      const raw = await backend.readFile(saved.path).catch(() => null);
      if (raw !== null) {
        const { state, text } = fromDisk(saved.path, raw);
        tab = makeTab(state, text);
      }
    }
    if (!tab) continue;
    tabs.push(tab);
    if (i <= session.active || !front) front = tab;
  }

  if (!front) {
    const { state } = fromDisk(null, "");
    const text = firstLaunch ? WELCOME : "";
    tabs.push((front = makeTab({ ...state, savedText: text }, text)));
  }
  display(front);
  if (requested) await openPath(requested);
  else await reloadIfUnedited(front);

  recording = true;
  writeSession();
  localStorage.removeItem(OLD_DRAFT_KEY);
  localStorage.removeItem("setting.lastFile");
}

async function start() {
  setView((settings.get("view") as View | null) ?? "split");
  setWrap(wrap);
  setSplit(Number(settings.get("split") ?? 0.5));

  highlightClasses = await backend.highlightClasses();

  await listen<string>("menu", (event) => perform(event.payload));

  await appWindow.onCloseRequested(async (event) => {
    event.preventDefault();
    await exclusive(async () => {
      if (!(await confirmQuit())) return;
      writeFinalSession();
      await appWindow.destroy();
    });
  });

  await appWindow.onDragDropEvent((event) => {
    if (event.payload.type !== "drop") return;
    const { paths, position } = event.payload;
    // Windows reports screen pixels; macOS and Linux already report CSS ones.
    const scale = navigator.userAgent.includes("Windows") ? window.devicePixelRatio : 1;
    if (!paths.length || isDialogOpen()) return;
    void exclusive(async () => {
      await openPaths(await insert.dropFiles(paths, position.x / scale, position.y / scale));
    });
  });

  window.addEventListener("beforeunload", writeSession);
  // Files next to the document may have changed while we were in the background.
  window.addEventListener("focus", requestCompile);

  await restoreSession(await backend.startupFile());
}

// Commands that touch documents wait until the tabs are back.
active = makeTab(fromDisk(null, "").state, "");
busy = true;
start()
  .catch((error) => {
    // Still offer a tab to work in. Nothing is recorded, so the last session
    // is there to try again with.
    if (!tabs.length) {
      tabs.push(active);
      updateTitle();
    }
    notify(`Startup failed: ${error}`, true);
  })
  .finally(() => (busy = false));
