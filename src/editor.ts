// The CodeMirror source editor.
import { closeBrackets, closeBracketsKeymap, completionKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import {
  bracketMatching,
  HighlightStyle,
  indentOnInput,
  indentUnit,
  syntaxHighlighting,
} from "@codemirror/language";
import { lintGutter, setDiagnostics } from "@codemirror/lint";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import {
  Compartment,
  EditorState,
  type Extension,
  Range,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  DecorationSet,
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import type { Diagnostic } from "./backend";

const setHighlights = StateEffect.define<DecorationSet>();

// Highlighting arrives asynchronously from the Typst parser. Until it does,
// the previous decorations move along with the edits.
const highlights = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, transaction) {
    value = value.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (effect.is(setHighlights)) value = effect.value;
    }
    return value;
  },
  provide: (field) => EditorView.decorations.from(field),
});

const wrapping = new Compartment();
/** What depends on whether the file is Typst or Markdown. */
const language = new Compartment();

// CodeMirror's Markdown grammar, in the colors Typst uses.
const markdownColors = HighlightStyle.define([
  { tag: tags.heading, class: "typ-heading" },
  { tag: tags.strong, class: "typ-strong" },
  { tag: tags.emphasis, class: "typ-emph" },
  { tag: tags.strikethrough, class: "typ-strike" },
  { tag: [tags.link, tags.url], class: "typ-label" },
  { tag: tags.monospace, class: "typ-raw" },
  { tag: tags.comment, class: "typ-comment" },
  { tag: [tags.processingInstruction, tags.contentSeparator], class: "typ-marker" },
  { tag: [tags.quote, tags.meta], class: "typ-punct" },
]);

export interface EditorHooks {
  onChange: () => void;
  onCursor: (line: number, column: number) => void;
  /** Editing shortcuts. */
  extensions: Extension[];
  /** Autocomplete and hover help, which only Typst files have. */
  typstExtensions: Extension[];
}

/** One document as it was left: text, undo history, selection and scroll. */
export interface EditorSnapshot {
  state: EditorState;
  scroll: StateEffect<unknown> | null;
}

export class Editor {
  readonly view: EditorView;
  private wrap: boolean;
  private markdown = false;
  private readonly hooks: EditorHooks;
  private marks = new Map<string, Decoration>();

  constructor(parent: HTMLElement, wrap: boolean, hooks: EditorHooks) {
    this.wrap = wrap;
    this.hooks = hooks;
    this.view = new EditorView({ parent, state: this.createState("") });
  }

  private createState(doc: string): EditorState {
    return EditorState.create({
      doc,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        history(),
        drawSelection(),
        indentOnInput(),
        indentUnit.of("  "),
        bracketMatching(),
        closeBrackets(),
        highlightSelectionMatches(),
        search({ top: true }),
        lintGutter(),
        language.of(this.languageExtensions()),
        wrapping.of(this.wrap ? EditorView.lineWrapping : []),
        this.hooks.extensions,
        EditorView.contentAttributes.of({ spellcheck: "false", "aria-label": "Typst source" }),
        keymap.of([
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          ...completionKeymap,
          indentWithTab,
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) this.hooks.onChange();
          if (update.docChanged || update.selectionSet) this.reportCursor(update.state);
        }),
      ],
    });
  }

  private languageExtensions(): Extension {
    if (this.markdown) {
      return [
        markdown({ base: markdownLanguage, completeHTMLTags: false }),
        syntaxHighlighting(markdownColors),
      ];
    }
    return [
      highlights,
      EditorState.languageData.of(() => [{ commentTokens: { line: "//" } }]),
      this.hooks.typstExtensions,
    ];
  }

  /** Switch between editing Typst and Markdown. */
  setMarkdown(markdown: boolean) {
    this.markdown = markdown;
    this.view.dispatch({ effects: language.reconfigure(this.languageExtensions()) });
  }

  private reportCursor(state: EditorState) {
    const head = state.selection.main.head;
    const line = state.doc.lineAt(head);
    this.hooks.onCursor(line.number, head - line.from + 1);
  }

  get text(): string {
    return this.view.state.doc.toString();
  }

  /**
   * A document that has not been shown yet, with a fresh undo history. `show`
   * sets it up for its language.
   */
  create(text: string): EditorSnapshot {
    return { state: this.createState(text), scroll: null };
  }

  snapshot(): EditorSnapshot {
    return { state: this.view.state, scroll: this.view.scrollSnapshot() };
  }

  /** Show another document. This does not count as a change to it. */
  show({ state, scroll }: EditorSnapshot, markdown: boolean) {
    this.markdown = markdown;
    this.view.setState(state);
    // Wrapping may have been toggled since the document was last on screen.
    const effects: StateEffect<unknown>[] = [
      wrapping.reconfigure(this.wrap ? EditorView.lineWrapping : []),
      language.reconfigure(this.languageExtensions()),
    ];
    if (scroll) effects.push(scroll);
    this.view.dispatch({ effects });
    this.reportCursor(this.view.state);
    this.view.focus();
  }

  /** Replace the whole text as an edit that can be undone. */
  replaceText(text: string) {
    const head = Math.min(this.view.state.selection.main.head, text.length);
    this.view.dispatch({
      changes: { from: 0, to: this.view.state.doc.length, insert: text },
      selection: { anchor: head },
    });
  }

  setWrap(wrap: boolean) {
    this.wrap = wrap;
    this.view.dispatch({
      effects: wrapping.reconfigure(wrap ? EditorView.lineWrapping : []),
    });
  }

  /** Apply `[from, to, tag]` triples; `classes` maps tags to CSS classes. */
  applyHighlights(spans: number[], classes: string[]) {
    const length = this.view.state.doc.length;
    const ranges: Range<Decoration>[] = [];
    for (let i = 0; i + 2 < spans.length; i += 3) {
      const from = spans[i];
      const to = Math.min(spans[i + 1], length);
      if (from >= to) continue;
      const name = classes[spans[i + 2]];
      let mark = this.marks.get(name);
      if (!mark) this.marks.set(name, (mark = Decoration.mark({ class: name })));
      ranges.push(mark.range(from, to));
    }
    this.view.dispatch({ effects: setHighlights.of(Decoration.set(ranges, true)) });
  }

  /** Underline problems that belong to this document. */
  showDiagnostics(diagnostics: Diagnostic[]) {
    const length = this.view.state.doc.length;
    const found = diagnostics.flatMap((d) => {
      if (d.from === null || d.to === null) return [];
      const from = Math.min(d.from, length);
      return [
        {
          from,
          to: Math.max(from, Math.min(d.to, length)),
          severity: d.severity,
          message: [d.message, ...d.hints.map((h) => `Hint: ${h}`)].join("\n"),
        },
      ];
    });
    found.sort((a, b) => a.from - b.from);
    this.view.dispatch(setDiagnostics(this.view.state, found));
  }

  jumpTo(offset: number) {
    const anchor = Math.min(offset, this.view.state.doc.length);
    this.view.dispatch({
      selection: { anchor },
      effects: EditorView.scrollIntoView(anchor, { y: "center" }),
    });
    this.view.focus();
  }
}
