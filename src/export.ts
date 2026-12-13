// Exporting the document as PDF, PNG, SVG or HTML.
import { message, save } from "@tauri-apps/plugin-dialog";
import { backend, type ExportFormat } from "./backend";
import { el, field, openDialog, select } from "./dialog";
import { isMarkdown, isRMarkdown } from "./documents";

export interface ExportHost {
  documentPath: () => string | null;
  documentText: () => string;
  notify: (text: string, isError?: boolean) => void;
}

export type ExportKind = ExportFormat["kind"];

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

let lastPpi = "144";

/** Ask for a PNG resolution; `null` if the window was closed. */
function choosePpi(): Promise<number | null> {
  const box = select(
    [
      ["72", "72 ppi (small)"],
      ["144", "144 ppi (screen)"],
      ["300", "300 ppi (print)"],
      ["600", "600 ppi (large)"],
    ],
    lastPpi,
  );
  return new Promise((resolve) => {
    let chosen: number | null = null;
    openDialog({
      title: "Export PNG",
      body: [
        field("Resolution", box),
        el("p", {
          className: "hint",
          textContent: "A document with several pages makes one numbered file per page.",
        }),
      ],
      submit: "Choose file…",
      onSubmit: async () => {
        lastPpi = box.value;
        chosen = Number(box.value);
      },
      onClose: () => resolve(chosen),
    });
  });
}

export async function exportAs(kind: ExportKind, host: ExportHost) {
  let format: ExportFormat;
  if (kind === "png") {
    const ppi = await choosePpi();
    if (ppi === null) return;
    format = { kind, ppi };
  } else {
    format = { kind };
  }

  const [label, extension] =
    kind === "markdown" ? ["Markdown", "md"] : [kind.toUpperCase(), kind];
  const path = host.documentPath();
  const stem = path ? path.replace(/\.[^.\\/]*$/, "") : "untitled";
  const target = await save({
    filters: [{ name: label, extensions: [extension] }],
    // From a Markdown file, the plain name would be the file itself; from R
    // Markdown it is free, and what R users expect.
    defaultPath: `${stem}${kind === "markdown" && isMarkdown(path) && !isRMarkdown(path) ? "-github" : ""}.${extension}`,
  });
  if (!target) return;

  const text = host.documentText();
  const failed = async (reason: string) => {
    await message(reason, { title: `${label} export failed`, kind: "error" });
    host.notify(`${label} not exported`, true);
  };
  host.notify(`Exporting ${label}…`);
  try {
    let outcome = await backend.exportDocument(path, text, target, format, false);
    if (outcome.status === "exists") {
      const { files } = outcome;
      const listed = files.slice(0, 5).join(", ") + (files.length > 5 ? ", …" : "");
      const buttons = { ok: "Replace", cancel: "Cancel" };
      const answer = await message(
        `${files.length === 1 ? "This file already exists" : "These files already exist"}: ${listed}. Replace?`,
        { title: `Export ${label}`, kind: "warning", buttons },
      );
      if (answer !== buttons.ok && answer !== "Ok") return host.notify(`${label} not exported`);
      outcome = await backend.exportDocument(path, text, target, format, true);
    }
    if (outcome.status === "failed") {
      return await failed(outcome.diagnostics.map((d) => d.message).join("\n"));
    }
    if (outcome.status !== "done") return;
    const { files, warnings } = outcome;
    const images = files.length - 1;
    const what =
      files.length === 1
        ? baseName(files[0])
        : kind === "markdown"
          ? `${files[0]} and ${images} image${images === 1 ? "" : "s"} in ${files[1].split("/")[0]}`
          : `${files.length} files, ${files[0]} to ${files[files.length - 1]}`;
    // Typst's HTML export drops page layout, among other things; say so.
    const note = warnings.length
      ? ` with ${warnings.length} warning${warnings.length === 1 ? "" : "s"}: ${warnings
          .map((w) => w.message)
          .join("; ")}`
      : "";
    host.notify(`Exported ${what}${note}`);
  } catch (error) {
    await failed(String(error));
  }
}
