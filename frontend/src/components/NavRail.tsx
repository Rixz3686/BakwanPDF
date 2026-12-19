import {
  BookOpen,
  FileArchive,
  FileText,
  FolderKanban,
  Layers,
  PenTool,
  ScanLine,
  Settings,
  Shield,
  Wrench,
} from "lucide-react";
import { t, type Lang } from "../i18n/translations";
import type { AppMode } from "../types/bakwan";

interface NavRailProps {
  mode: AppMode;
  lang: Lang;
  onModeChange: (mode: AppMode) => void;
}

const ITEMS: {
  id: AppMode;
  labelKey:
    | "nav_workspace"
    | "nav_viewer"
    | "nav_scanner"
    | "nav_toolkit"
    | "nav_annotate"
    | "nav_optimize"
    | "nav_security"
    | "nav_batch"
    | "nav_tools"
    | "nav_settings";
  icon: typeof ScanLine;
}[] = [
  { id: "Workspace", labelKey: "nav_workspace", icon: FolderKanban },
  { id: "Viewer", labelKey: "nav_viewer", icon: BookOpen },
  { id: "Scanner", labelKey: "nav_scanner", icon: ScanLine },
  { id: "PdfToolkit", labelKey: "nav_toolkit", icon: FileText },
  { id: "Annotate", labelKey: "nav_annotate", icon: PenTool },
  { id: "Optimize", labelKey: "nav_optimize", icon: FileArchive },
  { id: "Security", labelKey: "nav_security", icon: Shield },
  { id: "Batch", labelKey: "nav_batch", icon: Layers },
  { id: "Tools", labelKey: "nav_tools", icon: Wrench },
  { id: "Settings", labelKey: "nav_settings", icon: Settings },
];

export function NavRail({ mode, lang, onModeChange }: NavRailProps) {
  return (
    <nav
      aria-label="Navigasi Utama"
      className="flex w-[84px] shrink-0 flex-col gap-1 overflow-y-auto overflow-x-hidden border-r border-[var(--border-passive)] bg-[var(--bg-panel)] p-1.5"
    >
      {ITEMS.map((item) => {
        const Icon = item.icon;
        const active = mode === item.id;
        const label = t(lang, item.labelKey);
        return (
          <button
            key={item.id}
            type="button"
            title={label}
            onClick={() => onModeChange(item.id)}
            aria-current={active ? "page" : undefined}
            className={`flex flex-col items-center gap-1 rounded-lg px-1 py-2 text-[10px] font-medium transition-colors ${
              active
                ? "bg-[var(--accent-amber)] text-[var(--accent-text)]"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Icon className="h-4 w-4 shrink-0" />
            <span className="w-full whitespace-normal break-words text-center leading-tight">
              {label}
            </span>
          </button>
        );
      })}
    </nav>
  );
}
