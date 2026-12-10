import assert from "node:assert/strict";
import { test } from "node:test";
import { EditorState } from "@codemirror/state";
import {
  dropPosition,
  insertPictures,
  isPicture,
  isPicturePaste,
  markdownPicture,
  pastedName,
} from "./images.ts";

/** `|` marks the cursor. */
function insert(marked: string, markdown: boolean, count = 1) {
  const at = marked.indexOf("|");
  const state = EditorState.create({ doc: marked.replace("|", "") });
  const piece = markdown
    ? { text: markdownPicture("images/a.png"), cursor: 2 }
    : { text: "#figure(\n  caption: [],\n)", cursor: 21 };
  const pieces = Array.from({ length: count }, () => piece);
  const result = state.update(
    insertPictures(state, at, at, pieces, { markdown, inCode: false }),
  ).state;
  const head = result.selection.main.head;
  return `${result.sliceDoc(0, head)}|${result.sliceDoc(head)}`;
}

test("a figure gets its own line, with the cursor in the caption", () => {
  assert.equal(insert("|", false), "#figure(\n  caption: [|],\n)");
  assert.equal(insert("  one |two", false), "  one \n  #figure(\n    caption: [|],\n  )\n  two");
});

test("Markdown pictures are set apart by empty lines", () => {
  assert.equal(insert("|", true), "![|](images/a.png)");
  assert.equal(insert("one|\ntwo", true), "one\n\n![|](images/a.png)\n\ntwo");
  assert.equal(insert("|", true, 2), "![|](images/a.png)\n\n![](images/a.png)");
});

test("a drop in the middle of a line goes after it", () => {
  const state = EditorState.create({ doc: "one two\nthree" });
  assert.equal(dropPosition(state, 3), 7);
  assert.equal(dropPosition(state, 8), 8);
});

test("text beside a picture is pasted as text", () => {
  assert.ok(isPicturePaste("", ["image.png"]));
  assert.ok(isPicturePaste("plot.png", ["plot.png"]));
  assert.ok(!isPicturePaste("A table of results", ["image.png"]));
  assert.ok(!isPicturePaste("", []));
});

test("names screenshots by time and keeps other names", () => {
  const now = new Date(2026, 0, 2, 3, 4, 5);
  assert.equal(pastedName("image.png", "image/png", now), "pasted-20260102-030405.png");
  assert.equal(pastedName("", "image/jpeg", now), "pasted-20260102-030405.jpg");
  assert.equal(pastedName("plot.svg", "image/svg+xml", now), "plot.svg");
  assert.ok(isPicture("/a/B.HEIC"));
  assert.ok(!isPicture("/a/main.typ"));
});

test("an address with spaces is bracketed", () => {
  assert.equal(markdownPicture("my plots/a.png"), "![](<my plots/a.png>)");
});
