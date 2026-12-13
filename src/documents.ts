// Documents as they move between disk and tabs, and what is remembered about
// them between launches. No DOM or Tauri, so it can be tested on its own.

export interface DocumentState {
  path: string | null;
  /** Editor text as last loaded or saved. */
  savedText: string;
  /** Exact file contents as last loaded or saved, to notice outside edits. */
  diskText: string | null;
  /** The editor works with "\n"; these restore the file's own format. */
  crlf: boolean;
  bom: boolean;
}

export function fromDisk(path: string | null, raw: string): { state: DocumentState; text: string } {
  const bom = raw.startsWith("﻿");
  const body = bom ? raw.slice(1) : raw;
  const text = body.replace(/\r\n?/g, "\n");
  const state = {
    path,
    savedText: text,
    diskText: path === null ? null : raw,
    crlf: body.includes("\r\n"),
    bom,
  };
  return { state, text };
}

export function toDisk(text: string, state: DocumentState): string {
  return (state.bom ? "﻿" : "") + (state.crlf ? text.replace(/\n/g, "\r\n") : text);
}

export const baseName = (path: string) => path.split(/[\\/]/).pop() || path;

export interface Named {
  path: string | null;
  /** Tells untitled documents apart: 1, 2, ... */
  untitled: number;
}

export const nameOf = ({ path, untitled }: Named) =>
  path ? baseName(path) : untitled > 1 ? `Untitled ${untitled}` : "Untitled";

/** The smallest number no open untitled document is using. */
export function nextUntitled(open: Named[]): number {
  const used = new Set(open.filter((d) => d.path === null).map((d) => d.untitled));
  let n = 1;
  while (used.has(n)) n++;
  return n;
}

/**
 * Tab labels. Files that share a name, such as the `main.typ` of two projects,
 * also show as many parent folders as it takes to tell them apart.
 */
export function tabLabels(open: Named[]): string[] {
  const parts = open.map((d) => d.path?.split(/[\\/]/).filter(Boolean) ?? []);
  return open.map((d, i) => {
    const name = nameOf(d);
    const rivals = parts.filter((_, j) => j !== i && open[j].path && nameOf(open[j]) === name);
    if (!d.path || !rivals.length) return name;
    const folders = (path: string[], depth: number) => path.slice(-depth - 1, -1).join("/");
    let depth = 1;
    while (
      depth < parts[i].length - 1 &&
      rivals.some((other) => folders(other, depth) === folders(parts[i], depth))
    ) {
      depth++;
    }
    return `${name} — ${folders(parts[i], depth)}`;
  });
}

// ---------------------------------------------------------------- Markdown

/** Whether a file is Markdown, going by its name. The backend agrees. */
export const isMarkdown = (path: string | null) => /\.(md|markdown|rmd)$/i.test(path ?? "");

/** Markdown with R code, which can be run. */
export const isRMarkdown = (path: string | null) => /\.rmd$/i.test(path ?? "");

/** Commands that write or need Typst. */
const TYPST_ONLY = new Set([
  "underline",
  "term-list",
  "insert-equation",
  "insert-table",
  "insert-quote",
  "insert-code",
  "insert-outline",
  "insert-bibliography",
  "citations",
  "edit-at-cursor",
  "paste-markdown",
  "convert-markdown",
  "export-html",
]);

export const unavailableInMarkdown = (action: string) =>
  TYPST_ONLY.has(action) || action.startsWith("snippet-");

/** Whether a command cannot be used on the file at `path`. */
export function unavailableFor(path: string | null, action: string): boolean {
  if (action === "run-r") return !isRMarkdown(path);
  // The GitHub copy would not have the results of the R code.
  if (action === "export-markdown") return isRMarkdown(path);
  return isMarkdown(path) && unavailableInMarkdown(action);
}

/** The commands for Typst files only, snippets aside. */
export const TYPST_ONLY_ACTIONS: readonly string[] = [...TYPST_ONLY];

// ---------------------------------------------------------------- Session

/** An unsaved document, kept so that a crash does not lose it. */
export interface Draft extends DocumentState {
  text: string;
}

export interface SavedTab {
  path: string | null;
  draft: Draft | null;
}

export interface Session {
  tabs: SavedTab[];
  active: number;
}

function parseJson(raw: string | null): any {
  try {
    return JSON.parse(raw ?? "null");
  } catch {
    return null;
  }
}

const isDraft = (d: any): d is Draft =>
  typeof d?.text === "string" &&
  typeof d.savedText === "string" &&
  (d.path === null || typeof d.path === "string");

/**
 * The tabs to bring back. Versions without tabs kept one recovery copy and the
 * last file's path; they are read when there is no session yet.
 */
export function parseSession(
  raw: string | null,
  oldDraft: string | null,
  oldLastFile: string | null,
): Session {
  const saved = parseJson(raw);
  if (Array.isArray(saved?.tabs)) {
    const tabs: SavedTab[] = saved.tabs
      .map((t: any) => ({
        path: typeof t?.path === "string" ? t.path : null,
        draft: isDraft(t?.draft) ? t.draft : null,
      }))
      .filter((t: SavedTab) => t.path !== null || t.draft !== null);
    const active = Number.isInteger(saved.active) ? saved.active : 0;
    return { tabs, active: Math.max(0, Math.min(active, tabs.length - 1)) };
  }
  const draft = parseJson(oldDraft);
  if (isDraft(draft)) return { tabs: [{ path: draft.path, draft }], active: 0 };
  return { tabs: oldLastFile ? [{ path: oldLastFile, draft: null }] : [], active: 0 };
}

/**
 * What to remember about the open tabs. An untitled document with nothing
 * unsaved in it is not worth bringing back.
 */
export function buildSession(
  open: { state: DocumentState; text: string }[],
  active: number,
): Session {
  const tabs: SavedTab[] = [];
  let kept = 0;
  open.forEach(({ state, text }, i) => {
    const draft = text === state.savedText ? null : { ...state, text };
    if (state.path === null && !draft) return;
    // The tab in front, or else the nearest one before it.
    if (i <= active) kept = tabs.length;
    tabs.push({ path: state.path, draft });
  });
  return { tabs, active: kept };
}
