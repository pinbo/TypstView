import assert from "node:assert/strict";
import { test } from "node:test";
import { EditorState, type TransactionSpec } from "@codemirror/state";
import { isMarkdown, unavailableInMarkdown } from "./documents.ts";
import {
  insertMarkdownFootnote,
  insertMarkdownLink,
  setMarkdownHeading,
  toggleMarkdownList,
  toggleMarkdownQuote,
  toggleMarkdownStyle,
} from "./markdown-format.ts";

/** Run a command on text in which `|` marks the ends of the selection. */
function apply(command: (state: EditorState) => TransactionSpec, marked: string): string {
  const anchor = marked.indexOf("|");
  const second = marked.indexOf("|", anchor + 1);
  const head = second < 0 ? anchor : second - 1;
  const state = EditorState.create({ doc: marked.replaceAll("|", ""), selection: { anchor, head } });
  const next = state.update(command(state)).state;
  const { from, to } = next.selection.main;
  const doc = next.doc.toString();
  return from === to
    ? `${doc.slice(0, from)}|${doc.slice(from)}`
    : `${doc.slice(0, from)}|${doc.slice(from, to)}|${doc.slice(to)}`;
}

test("markdown styles toggle, and bold and italic share their stars", () => {
  const bold = (s: EditorState) => toggleMarkdownStyle(s, "bold");
  const italic = (s: EditorState) => toggleMarkdownStyle(s, "italic");
  assert.equal(apply(bold, "a |word| b"), "a **|word|** b");
  assert.equal(apply(bold, "a **|word|** b"), "a |word| b");
  assert.equal(apply(bold, "a |**word**| b"), "a |word| b");
  assert.equal(apply(italic, "**|word|**"), "***|word|***");
  assert.equal(apply(italic, "***|word|***"), "**|word|**");
  assert.equal(apply(bold, "***|word|***"), "*|word|*");
  assert.equal(apply(italic, "*|word|*"), "|word|");
  assert.equal(apply(bold, "*|word|*"), "***|word|***");
  assert.equal(apply(italic, "|**word**|"), "*|**word**|*");
  assert.equal(apply(bold, "| spaced |"), " **|spaced|** ");
  assert.equal(apply(bold, "x |"), "x **|**");
  assert.equal(apply((s) => toggleMarkdownStyle(s, "strike"), "|gone|"), "~~|gone|~~");
  assert.equal(apply((s) => toggleMarkdownStyle(s, "inline-code"), "`|code|`"), "|code|");
});

test("markdown headings, lists and quotes", () => {
  assert.equal(apply((s) => setMarkdownHeading(s, 2), "# Ti|tle"), "## Ti|tle");
  assert.equal(apply((s) => setMarkdownHeading(s, 0), "### Ti|tle"), "Ti|tle");
  assert.equal(apply((s) => toggleMarkdownList(s, "numbered"), "|- a\n\n- b|"), "|1. a\n\n2. b|");
  assert.equal(apply((s) => toggleMarkdownList(s, "bullet"), "|a\n  b|"), "- |a\n  - b|");
  assert.equal(apply((s) => toggleMarkdownList(s, "bullet"), "- [x] do|ne"), "do|ne");
  assert.equal(apply(toggleMarkdownQuote, "|a\n\nb|"), "> |a\n>\n> b|");
  assert.equal(apply(toggleMarkdownQuote, "> a|"), "a|");
});

test("markdown links, images and footnotes", () => {
  assert.equal(apply((s) => insertMarkdownLink(s, false), "see |here|"), "see [here](|url|)");
  assert.equal(
    apply((s) => insertMarkdownLink(s, false), "|https://a.example/(x)|"),
    "[|text|](https://a.example/%28x%29)",
  );
  assert.equal(apply((s) => insertMarkdownLink(s, true), "|"), "![|description|](image.png)");
  assert.equal(apply(insertMarkdownFootnote, "Claim.|\n"), "Claim.[^1]\n\n[^1]: |");
  assert.equal(
    apply(insertMarkdownFootnote, "A[^1] B|\n\n[^1]: one"),
    "A[^1] B[^2]\n\n[^1]: one\n[^2]: |",
  );
});

test("files are Markdown by name, and some actions are not for them", () => {
  assert.ok(isMarkdown("/a/notes.md") && isMarkdown("C:\\a\\README.MARKDOWN"));
  assert.ok(!isMarkdown("/a/md") && !isMarkdown("/a/x.md.typ") && !isMarkdown(null));
  for (const action of ["underline", "text-color", "insert-table", "snippet-date", "export-html"]) {
    assert.ok(unavailableInMarkdown(action), action);
  }
  for (const action of ["bold", "comment", "insert-link", "symbols", "export", "export-png", "save"]) {
    assert.ok(!unavailableInMarkdown(action), action);
  }
});
