import assert from "node:assert/strict";
import { test } from "node:test";
import { buildSession, fromDisk, nextUntitled, parseSession, tabLabels, toDisk } from "./documents.ts";

test("a file keeps its byte order mark and line endings", () => {
  const raw = "\uFEFFone\r\ntwo\r\n";
  const { state, text } = fromDisk("/a.typ", raw);
  assert.equal(text, "one\ntwo\n");
  assert.equal(toDisk(text, state), raw);
});

test("tabs with the same file name show their folders", () => {
  const open = [
    { path: "/work/paper/main.typ", untitled: 0 },
    { path: "/work/thesis/main.typ", untitled: 0 },
    { path: "C:\\work\\notes.typ", untitled: 0 },
    { path: null, untitled: 1 },
    { path: null, untitled: 2 },
  ];
  assert.deepEqual(tabLabels(open), [
    "main.typ — paper",
    "main.typ — thesis",
    "notes.typ",
    "Untitled",
    "Untitled 2",
  ]);
  assert.deepEqual(
    tabLabels([
      { path: "/a/src/main.typ", untitled: 0 },
      { path: "/b/src/main.typ", untitled: 0 },
    ]),
    ["main.typ — a/src", "main.typ — b/src"],
  );
});

test("new untitled documents reuse the lowest free number", () => {
  assert.equal(nextUntitled([]), 1);
  assert.equal(nextUntitled([{ path: null, untitled: 2 }]), 1);
  assert.equal(
    nextUntitled([
      { path: null, untitled: 1 },
      { path: "/x.typ", untitled: 2 },
    ]),
    2,
  );
});

const open = (path: string | null, savedText: string, text = savedText) => ({
  state: { path, savedText, diskText: path && savedText, crlf: false, bom: false },
  text,
});

test("a session keeps files and unsaved text but not empty untitled tabs", () => {
  const session = buildSession(
    [open("/a.typ", "a"), open(null, ""), open(null, "", "typed"), open("/b.typ", "b", "edited")],
    3,
  );
  assert.deepEqual(
    session.tabs.map((t) => [t.path, t.draft?.text ?? null]),
    [
      ["/a.typ", null],
      [null, "typed"],
      ["/b.typ", "edited"],
    ],
  );
  assert.equal(session.active, 2);
  assert.deepEqual(parseSession(JSON.stringify(session), null, null), session);
});

test("when the front tab is not kept, the one before it comes forward", () => {
  const tabs = [open("/a.typ", "a"), open("/b.typ", "b"), open(null, ""), open("/c.typ", "c")];
  assert.equal(buildSession(tabs, 2).active, 1);
  assert.equal(buildSession([open(null, "")], 0).active, 0);
});

test("the recovery copy and last file of earlier versions are still read", () => {
  const draft = { ...open("/a.typ", "a").state, text: "unsaved" };
  assert.deepEqual(parseSession(null, JSON.stringify(draft), "/b.typ").tabs, [
    { path: "/a.typ", draft },
  ]);
  assert.deepEqual(parseSession(null, null, "/b.typ").tabs, [{ path: "/b.typ", draft: null }]);
  assert.deepEqual(parseSession(null, null, null).tabs, []);
  // A session with no tabs is not a missing session.
  assert.deepEqual(parseSession('{"tabs":[],"active":0}', null, "/b.typ").tabs, []);
  assert.deepEqual(parseSession("not json", "{", null).tabs, []);
});
