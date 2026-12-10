// Pictures pasted or dropped into a document: which they are, what they are
// called, and what is written for them.
import { EditorSelection, type EditorState, type TransactionSpec } from "@codemirror/state";

/** Includes formats Typst cannot show, so that they are refused with a reason. */
const PICTURE = /\.(png|jpe?g|gif|svg|webp|pdf|bmp|tiff?|heic|heif|avif)$/i;

export const isPicture = (path: string) => PICTURE.test(path);

const EXTENSIONS: Record<string, string> = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/svg+xml": "svg",
  "image/webp": "webp",
  "application/pdf": "pdf",
};

/**
 * The name to save a pasted picture under. A screenshot arrives without one,
 * or as `image.png`, and gets the time instead.
 */
export function pastedName(name: string, type: string, now: Date): string {
  if (name && !/^image\.\w+$/i.test(name)) return name;
  const two = (n: number) => String(n).padStart(2, "0");
  const day = `${now.getFullYear()}${two(now.getMonth() + 1)}${two(now.getDate())}`;
  const time = `${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `pasted-${day}-${time}.${EXTENSIONS[type] ?? type.split("/")[1] ?? "png"}`;
}

/**
 * Whether a paste is about its pictures. Office programs put a picture of the
 * copied text beside the text itself, which is what should be pasted then.
 * A file copied in the file manager comes with its name as the text.
 */
export function isPicturePaste(text: string, names: string[]): boolean {
  return (
    names.length > 0 &&
    text.split(/[\r\n]+/).every((line) => !line.trim() || names.some((n) => line.endsWith(n)))
  );
}

export function markdownPicture(path: string): string {
  // A bare address ends at a space or a closing parenthesis.
  const target = /[\s()<>]/.test(path) ? `<${path.replace(/[<>]/g, "\\$&")}>` : path;
  return `![](${target})`;
}

/** One picture's source, and where in it the cursor belongs. */
export interface Piece {
  text: string;
  cursor: number;
}

/**
 * A dropped picture goes between lines, not inside one: before the line when
 * dropped at its start, otherwise after it.
 */
export function dropPosition(state: EditorState, at: number): number {
  const line = state.doc.lineAt(at);
  return at === line.from ? at : line.to;
}

/**
 * Put pictures over `[from, to]`, each on its own line, with the cursor in the
 * first one. Inside code they stay in the line and are separated by commas.
 */
export function insertPictures(
  state: EditorState,
  from: number,
  to: number,
  pieces: Piece[],
  { markdown, inCode }: { markdown: boolean; inCode: boolean },
): TransactionSpec {
  const start = state.doc.lineAt(from);
  const end = state.doc.lineAt(to);
  const indent = /^[ \t]*/.exec(start.text)![0];
  // Markdown needs an empty line to set a picture apart from a paragraph.
  const gap = markdown ? "\n" : "";
  let before = "";
  let after = "";
  if (!inCode) {
    if (state.sliceDoc(start.from, from).trim()) before = `${gap}\n${indent}`;
    else if (markdown && start.number > 1 && state.doc.line(start.number - 1).text.trim()) {
      before = "\n";
    }
    if (state.sliceDoc(to, end.to).trim()) after = `${gap}\n${indent}`;
    else if (markdown && end.number < state.doc.lines && state.doc.line(end.number + 1).text.trim()) {
      after = "\n";
    }
  }
  const separator = inCode ? ", " : `${gap}\n${indent}`;
  const body = pieces.map((p) => p.text.replace(/\n/g, `\n${indent}`)).join(separator);
  const first = pieces[0];
  const cursor =
    from +
    before.length +
    first.cursor +
    // Lines before the cursor have been indented.
    (first.text.slice(0, first.cursor).split("\n").length - 1) * indent.length;
  return {
    changes: { from, to, insert: before + body + after },
    selection: EditorSelection.cursor(cursor),
  };
}
