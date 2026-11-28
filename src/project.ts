// The New Project window.
import { open } from "@tauri-apps/plugin-dialog";
import { backend } from "./backend";
import { button, el, field, input, openDialog } from "./dialog";

/** Resolves to the new project, or `null` if the window was closed. */
export function newProjectDialog(
  folder: string,
  remember: (folder: string) => void,
): Promise<{ main: string; warning: string | null } | null> {
  const name = input("", "my-paper");
  const location = input(folder, "Folder to create the project in");
  const browse = button("Choose…", () => {
    void open({ directory: true, multiple: false, defaultPath: location.value || undefined }).then(
      (chosen) => {
        if (chosen) location.value = chosen;
      },
    );
  });

  return new Promise((resolve) => {
    let created: { main: string; warning: string | null } | null = null;
    openDialog({
      title: "New Project",
      body: [
        field("Name", name),
        field("Location", location),
        browse,
        el("p", {
          className: "hint",
          textContent:
            "Makes a folder with main.typ, template.typ, sections/, refs.bib, figures/, README.md and .gitignore, and runs git init.",
        }),
      ],
      submit: "Create",
      onSubmit: async () => {
        const parent = location.value.trim();
        created = await backend.createProject(parent, name.value);
        remember(parent);
      },
      onClose: () => resolve(created),
    });
  });
}
