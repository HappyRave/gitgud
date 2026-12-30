import { prefs, setDensity, setTheme, toggleIgnoreWhitespace, toggleSplit } from "$lib/prefs.svelte";
import { stepTextSize } from "$lib/textSize";
import { openWhatsNew } from "$lib/updates/whatsNew.svelte";

/** A line of the command palette: it runs, or asks for a branch first. */
export interface PaletteCommand {
  id: string;
  label: string;
  /** What it acts on, when that isn't the open repo. */
  group?: string;
  git?: string;
  hint?: string;
  disabled?: boolean;
  run?: () => void;
  onbranch?: (branch: string) => void;
}

/** What the command palette can do outside a repo. */
export interface PaletteAppActions {
  onopenrepo: () => void;
  onscanfolder: () => void;
  onclone: () => void;
  onquickswitch: () => void;
  onshortcuts: () => void;
  onsettings: () => void;
}

const THEMES = ["system", "light", "dark"] as const;

export function appCommands(app: PaletteAppActions): PaletteCommand[] {
  const otherDensity = prefs.density === "compact" ? "standard" : "compact";
  return [
    { id: "toggle-split", label: `Diff layout: switch to ${prefs.split ? "unified" : "side-by-side split"}`, group: "View", hint: "Ctrl+D", run: toggleSplit },
    { id: "toggle-ws", label: `Diff: ${prefs.ignoreWhitespace ? "show" : "ignore"} whitespace changes`, group: "View", run: toggleIgnoreWhitespace },
    { id: "toggle-density", label: `Graph density: switch to ${otherDensity}`, group: "View", run: () => setDensity(otherDensity) },
    { id: "text-larger", label: `Larger text (now ${prefs.textSize} %)`, group: "View", hint: "Ctrl+=", run: () => void stepTextSize(1) },
    { id: "text-smaller", label: `Smaller text (now ${prefs.textSize} %)`, group: "View", hint: "Ctrl+-", run: () => void stepTextSize(-1) },
    {
      id: "theme-cycle",
      label: `Theme: switch (current: ${prefs.theme})`,
      group: "View",
      run: () => setTheme(THEMES[(THEMES.indexOf(prefs.theme) + 1) % THEMES.length]),
    },
    { id: "quick-switch", label: "Go to repository…", group: "Library", hint: "Ctrl+P", run: app.onquickswitch },
    { id: "open-repo", label: "Open local repository…", group: "Library", run: app.onopenrepo },
    { id: "scan-folder", label: "Scan folder for repositories…", group: "Library", run: app.onscanfolder },
    { id: "clone-repo", label: "Clone repository from URL…", group: "Library", git: "git clone", run: app.onclone },
    { id: "settings", label: "Open settings", group: "Application", hint: "Ctrl+,", run: app.onsettings },
    { id: "shortcuts", label: "Keyboard shortcuts", group: "Application", hint: "?", run: app.onshortcuts },
    { id: "whats-new", label: "What's new in gitgud…", group: "Application", run: () => openWhatsNew() },
  ];
}
