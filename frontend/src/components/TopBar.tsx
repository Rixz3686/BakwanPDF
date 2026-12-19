import { Redo2, Trash2, Undo2 } from "lucide-react";
import type { AppMode } from "../types/bakwan";

interface TopBarProps {
  mode: AppMode;
  activeDocLabel: string;
  canUndo: boolean;
  canRedo: boolean;
  onUndo: () => void;
  onRedo: () => void;
  canClear?: boolean;
  onClearWorkspace?: () => void;
}

export function TopBar({
  mode,
  activeDocLabel,
  canUndo,
  canRedo,
  onUndo,
  onRedo,
  canClear = false,
  onClearWorkspace,
}: TopBarProps) {
  return (
    <header className="flex h-12 shrink-0 items-center justify-between border-b border-[var(--border-passive)] bg-[var(--bg-panel)] px-4">
      <div className="flex items-center gap-3">
        <img
          src="/bakwan_mascot.png"
          alt="BakwanPDF"
          className="h-7 w-7 rounded object-contain"
        />
        <span className="text-sm font-semibold tracking-tight text-[var(--text-primary)]">
          BakwanPDF
        </span>
        <span className="rounded bg-[var(--bg-elevated)] px-2 py-0.5 text-[11px] font-medium text-[var(--accent-amber)]">
          {mode}
        </span>
      </div>

      <div className="flex items-center gap-2">
        <span className="max-w-xs truncate rounded-md border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1 text-xs text-[var(--text-secondary)]">
          {activeDocLabel}
        </span>

        {mode === "PdfToolkit" && (
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={!canUndo}
              onClick={onUndo}
              title="Undo (Ctrl+Z)"
              className="flex items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] transition-colors hover:border-[var(--border-active)] disabled:cursor-not-allowed disabled:opacity-40"
            >
              <Undo2 className="h-3.5 w-3.5" />
              Undo
            </button>
            <button
              type="button"
              disabled={!canRedo}
              onClick={onRedo}
              title="Redo (Ctrl+Y)"
              className="flex items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] transition-colors hover:border-[var(--border-active)] disabled:cursor-not-allowed disabled:opacity-40"
            >
              <Redo2 className="h-3.5 w-3.5" />
              Redo
            </button>
          </div>
        )}

        {onClearWorkspace && (
          <button
            type="button"
            disabled={!canClear}
            onClick={onClearWorkspace}
            title="Kosongkan workspace pada menu ini"
            className="flex items-center gap-1 rounded-md border border-[var(--danger-border)] bg-[var(--danger-bg)] px-2.5 py-1 text-xs font-medium text-[var(--danger-text)] transition-opacity hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-35"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Kosongkan
          </button>
        )}
      </div>
    </header>
  );
}
