export type Lang = "id" | "en";

const DICT = {
  id: {
    nav_workspace: "Workspace",
    nav_viewer: "Viewer",
    nav_scanner: "Scanner",
    nav_toolkit: "Toolkit",
    nav_annotate: "Anotasi",
    nav_optimize: "Kompres & Ekspor",
    nav_security: "Keamanan",
    nav_batch: "Batch",
    nav_tools: "Alat Lain",
    nav_settings: "Pengaturan",
    undo: "Undo",
    redo: "Redo",
  },
  en: {
    nav_workspace: "Workspace",
    nav_viewer: "Viewer",
    nav_scanner: "Scanner",
    nav_toolkit: "Toolkit",
    nav_annotate: "Annotate",
    nav_optimize: "Optimize",
    nav_security: "Security",
    nav_batch: "Batch",
    nav_tools: "Tools",
    nav_settings: "Settings",
    undo: "Undo",
    redo: "Redo",
  },
} as const;

type TranslationKey = keyof (typeof DICT)["id"];

export function t(lang: Lang, key: TranslationKey): string {
  return DICT[lang][key] ?? DICT.id[key];
}
