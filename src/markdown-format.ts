// Formatting commands for Markdown files. Like format.ts, each is a pure
// function from editor state to a change.
import { type ChangeSpec, EditorSelection, EditorState, type TransactionSpec } from "@codemirror/state";

export const MARKDOWN_STYLES = {
  bold: "**",
  italic: "*",
  strike: "~~",
  "inline-code": "`",
} as const;

export type MarkdownStyle = keyof typeof MARKDOWN_STYLES;

/** How many times `mark` repeats, going from `at` in the given direction. */
function run(text: string, at: number, step: 1 | -1, mark: string): number {
  let count = 0;
  while (text[at + count * step] === mark) count++;
  return count;
}

/**
 * Whether delimiters of this length on both sides include the style. Stars are
 * shared: one is italic, two are bold and three are both.
 */
function has(style: MarkdownStyle, before: number, after: number): boolean {
  const count = Math.min(before, after);
  if (style === "italic") return count % 2 === 1;
  if (style === "inline-code") return count > 0;
  return count >= 2;
}

/** Add the style around each selection, or remove it if it is already there. */
export function toggleMarkdownStyle(state: EditorState, style: MarkdownStyle): TransactionSpec {
  const delimiter: string = MARKDOWN_STYLES[style];
  const mark = delimiter[0];
  const size = delimiter.length;
  const doc = state.doc.toString();

  return state.changeByRange((range) => {
    const { from, to } = range;
    const text = doc.slice(from, to);
    // The delimiters just outside the selection...
    if (has(style, run(doc, from - 1, -1, mark), run(doc, to, 1, mark))) {
      return {
        changes: [
          { from: from - size, to: from },
          { from: to, to: to + size },
        ],
        range: EditorSelection.range(from - size, to - size),
      };
    }
    // ...or selected along with the text.
    const lead = run(text, 0, 1, mark);
    if (lead < text.length && has(style, lead, run(text, text.length - 1, -1, mark))) {
      const inner = text.slice(size, -size);
      return {
        changes: { from, to, insert: inner },
        range: EditorSelection.range(from, from + inner.length),
      };
    }
    // Markdown ignores delimiters next to a space, so leave spaces outside.
    const blank = !text.trim();
    const start = from + (blank ? 0 : text.length - text.trimStart().length);
    const end = blank ? to : from + text.trimEnd().length;
    return {
      changes: [
        { from: start, insert: delimiter },
        { from: end, insert: delimiter },
      ],
      range: EditorSelection.range(start + size, end + size),
    };
  });
}

/** The commands that Markdown can only write as HTML tags. */
export const MARKDOWN_TAGS = {
  highlight: "mark",
  subscript: "sub",
  superscript: "sup",
} as const;

export type MarkdownTag = keyof typeof MARKDOWN_TAGS;

/** The short forms of two of them, `x^2^` and `H~2~O`. */
const SHORT: Partial<Record<MarkdownTag, string>> = { subscript: "~", superscript: "^" };

/** Whether every closing tag in `text` follows its own opening tag. */
function balanced(text: string, name: string): boolean {
  let depth = 0;
  for (const [token] of text.matchAll(new RegExp(`</?${name}>`, "g"))) {
    depth += token[1] === "/" ? -1 : 1;
    if (depth < 0) return false;
  }
  return depth === 0;
}

/** Put the tag around each selection, or take it away if it is already there. */
export function toggleMarkdownTag(state: EditorState, command: MarkdownTag): TransactionSpec {
  const name = MARKDOWN_TAGS[command];
  const open = `<${name}>`;
  const close = `</${name}>`;
  const short = SHORT[command];
  const doc = state.doc.toString();

  return state.changeByRange((range) => {
    const { from, to } = range;
    const text = doc.slice(from, to);
    const around = (before: string, after: string) =>
      from >= before.length &&
      doc.slice(from - before.length, from) === before &&
      doc.startsWith(after, to);
    /** Take away what is just outside the selection. */
    const unwrap = (before: number, after: number) => ({
      changes: [
        { from: from - before, to: from },
        { from: to, to: to + after },
      ],
      range: EditorSelection.range(from - before, to - before),
    });
    if (around(open, close) && balanced(text, name)) return unwrap(open.length, close.length);
    // A lone `~` or `^` on each side, with no spaces between.
    if (
      short &&
      text &&
      !/\s/.test(text) &&
      around(short, short) &&
      run(doc, from - 1, -1, short) === 1 &&
      run(doc, to, 1, short) === 1
    ) {
      return unwrap(1, 1);
    }
    // The tags were selected along with the text.
    const inner = text.slice(open.length, text.length - close.length);
    if (
      text.length >= open.length + close.length &&
      text.startsWith(open) &&
      text.endsWith(close) &&
      balanced(inner, name)
    ) {
      return {
        changes: { from, to, insert: inner },
        range: EditorSelection.range(from, from + inner.length),
      };
    }
    // Leave surrounding spaces outside the tags.
    const blank = !text.trim();
    const start = from + (blank ? 0 : text.length - text.trimStart().length);
    const end = blank ? to : from + text.trimEnd().length;
    return {
      changes: [
        { from: start, insert: open },
        { from: end, insert: close },
      ],
      range: EditorSelection.range(start + open.length, end + open.length),
    };
  });
}

// A `span` that sets nothing but the color, so it is safe to rewrite.
const SPAN = String.raw`<span style="color:\s*(?:#[0-9a-fA-F]{3,8}|[a-zA-Z]+);?">`;
const SPAN_BEFORE = new RegExp(`${SPAN}$`);
const SPAN_START = new RegExp(`^${SPAN}`);
const SPAN_END = "</span>";

/** Whether every `span` that `text` opens or closes is matched within it. */
function spansBalanced(text: string): boolean {
  let depth = 0;
  for (const [token] of text.matchAll(/<\/?span\b[^>]*>/g)) {
    depth += token[1] === "/" ? -1 : 1;
    if (depth < 0) return false;
  }
  return depth === 0;
}

/**
 * Color each selection with `color`, a CSS color such as `#ff4136`, or take its
 * color away when `color` is null. Recoloring replaces the old color.
 */
export function setMarkdownTextColor(state: EditorState, color: string | null): TransactionSpec {
  const open = color === null ? "" : `<span style="color: ${color}">`;

  return state.changeByRange((range) => {
    const { from, to } = range;
    const text = state.sliceDoc(from, to);

    // The span is just outside the selection, or selected with it.
    const outside = SPAN_BEFORE.exec(state.sliceDoc(Math.max(0, from - 60), from))?.[0];
    const selected = SPAN_START.exec(text)?.[0];
    let found: { start: number; end: number; inner: string } | null = null;
    if (
      outside &&
      state.sliceDoc(to, to + SPAN_END.length) === SPAN_END &&
      spansBalanced(text)
    ) {
      found = { start: from - outside.length, end: to + SPAN_END.length, inner: text };
    } else if (selected && text.endsWith(SPAN_END)) {
      const inner = text.slice(selected.length, -SPAN_END.length);
      if (spansBalanced(inner)) found = { start: from, end: to, inner };
    }

    if (found) {
      const { start, end, inner } = found;
      const insert = color === null ? inner : `${open}${inner}${SPAN_END}`;
      const anchor = start + open.length;
      return {
        changes: { from: start, to: end, insert },
        range: EditorSelection.range(anchor, anchor + inner.length),
      };
    }
    if (color === null) return { range };

    // Leave surrounding spaces outside the tags.
    const blank = !text.trim();
    const start = from + (blank ? 0 : text.length - text.trimStart().length);
    const end = blank ? to : from + text.trimEnd().length;
    return {
      changes: [
        { from: start, insert: open },
        { from: end, insert: SPAN_END },
      ],
      range: EditorSelection.range(start + open.length, end + open.length),
    };
  });
}

/** The lines touched by any selection, each once. */
function selectedLines(state: EditorState) {
  const lines = new Map<number, ReturnType<EditorState["doc"]["line"]>>();
  for (const { from, to } of state.selection.ranges) {
    const first = state.doc.lineAt(from).number;
    const end = to > from && state.doc.lineAt(to).from === to ? to - 1 : to;
    for (let n = first; n <= state.doc.lineAt(end).number; n++) lines.set(n, state.doc.line(n));
  }
  return [...lines.values()];
}

/** Apply changes, keeping a cursor that sits at an insertion point after it. */
function withCursorAfterInserts(state: EditorState, specs: ChangeSpec[]): TransactionSpec {
  const changes = state.changes(specs);
  return { changes, selection: state.selection.map(changes, 1) };
}

export function setMarkdownHeading(state: EditorState, level: number): TransactionSpec {
  const changes = selectedLines(state).map((line) => {
    const old = /^#{1,6}(\s+|$)/.exec(line.text)?.[0].length ?? 0;
    return { from: line.from, to: line.from + old, insert: level ? `${"#".repeat(level)} ` : "" };
  });
  return withCursorAfterInserts(state, changes);
}

const LIST_MARKER = /^(\s*)(?:[-*+]\s+(?:\[[ xX]\]\s+)?|\d+[.)]\s+)/;

/** Make the selected lines list items, or plain lines if they all are. */
export function toggleMarkdownList(state: EditorState, kind: "bullet" | "numbered"): TransactionSpec {
  const matches = kind === "bullet" ? /^\s*[-*+]\s/ : /^\s*\d+[.)]\s/;
  const all = selectedLines(state);
  const lines = all.length > 1 ? all.filter((l) => l.text.trim()) : all;
  const remove = lines.every((l) => matches.test(l.text));
  const changes = lines.map((line, i) => {
    const old = LIST_MARKER.exec(line.text);
    const indent = old?.[1] ?? /^\s*/.exec(line.text)![0];
    const marker = remove ? "" : kind === "bullet" ? "- " : `${i + 1}. `;
    return { from: line.from, to: line.from + (old?.[0].length ?? indent.length), insert: indent + marker };
  });
  return withCursorAfterInserts(state, changes);
}

/** Quote the selected lines, or unquote them if they all are quoted. */
export function toggleMarkdownQuote(state: EditorState): TransactionSpec {
  const lines = selectedLines(state);
  const remove = lines.every((l) => /^>/.test(l.text));
  const changes = lines.map((line) =>
    remove
      ? { from: line.from, to: line.from + /^> ?/.exec(line.text)![0].length, insert: "" }
      : { from: line.from, insert: line.text ? "> " : ">" },
  );
  return withCursorAfterInserts(state, changes);
}

/**
 * A link or image around the selection, with the part still to be filled in
 * selected. A selected web address becomes the target.
 */
export function insertMarkdownLink(state: EditorState, image: boolean): TransactionSpec {
  const { from, to } = state.selection.main;
  const text = state.sliceDoc(from, to).trim();
  const isUrl = /^(https?:\/\/|mailto:)\S+$/.test(text);
  const label = isUrl || !text ? (image ? "description" : "text") : text;
  const target = isUrl ? text.replace(/\(/g, "%28").replace(/\)/g, "%29") : image ? "image.png" : "url";
  const open = `${image ? "!" : ""}[`;
  const insert = `${open}${label}](${target})`;
  const labelStart = from + open.length;
  const targetStart = labelStart + label.length + 2;
  const select =
    isUrl || !text
      ? EditorSelection.range(labelStart, labelStart + label.length)
      : EditorSelection.range(targetStart, targetStart + target.length);
  return { changes: { from, to, insert }, selection: EditorSelection.create([select]) };
}

/** A footnote reference here, with its text started at the end of the file. */
export function insertMarkdownFootnote(state: EditorState): TransactionSpec {
  const doc = state.doc.toString();
  const used = new Set([...doc.matchAll(/\[\^(\d+)\]/g)].map((m) => Number(m[1])));
  let n = 1;
  while (used.has(n)) n++;
  const at = state.selection.main.to;
  const reference = `[^${n}]`;
  // Definitions follow one another; anything else needs a blank line first.
  const ending = /\n*$/.exec(doc)![0].length;
  const lastLine = doc.trimEnd().split("\n").pop() ?? "";
  const wanted = /^\[\^[^\]]+\]:/.test(lastLine) ? 1 : 2;
  const definition = `${"\n".repeat(Math.max(0, wanted - ending))}[^${n}]: `;
  const changes = state.changes([
    { from: at, insert: reference },
    { from: doc.length, insert: definition },
  ]);
  return {
    changes,
    selection: { anchor: doc.length + reference.length + definition.length },
  };
}
