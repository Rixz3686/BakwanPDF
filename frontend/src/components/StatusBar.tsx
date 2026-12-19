import { XCircle } from "lucide-react";
import type { EngineStatusDto, JobProgress } from "../types/bakwan";

interface StatusBarProps {
  leftSummary: string;
  statusMessage: string;
  statusIsError: boolean;
  engineStatus: EngineStatusDto | null;
  jobProgress: JobProgress | null;
  onCancelJob: (jobId: string) => void;
}

export function StatusBar({
  leftSummary,
  statusMessage,
  statusIsError,
  engineStatus,
  jobProgress,
  onCancelJob,
}: StatusBarProps) {
  const pct =
    jobProgress && jobProgress.total > 0
      ? Math.round((jobProgress.current / jobProgress.total) * 100)
      : 0;

  return (
    <footer className="flex h-8 shrink-0 items-center justify-between border-t border-[var(--border-passive)] bg-[var(--bg-panel)] px-4 text-xs">
      <div className="flex items-center gap-3 text-[var(--text-secondary)]">
        <span>{leftSummary}</span>
        {engineStatus && (
          <span
            className={`rounded px-1.5 py-0.5 text-[11px] font-medium ${
              engineStatus.pdfiumAvailable
                ? "bg-emerald-950/60 text-emerald-300"
                : "bg-[var(--danger-bg)] text-[var(--danger-text)]"
            }`}
          >
            {engineStatus.pdfiumAvailable ? "PDFium Aktif" : "PDFium Hilang"}
          </span>
        )}
        {engineStatus && (
          <span className="rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[11px] text-[var(--text-secondary)]">
            {engineStatus.ocr.tesseractAvailable
              ? "OCR: PDFium + Tesseract"
              : engineStatus.ocr.windowsOcrAvailable
                ? "OCR: PDFium + Windows OCR"
                : "OCR: PDFium Teks"}
          </span>
        )}
      </div>

      <div className="flex items-center gap-3">
        {jobProgress && (
          <div className="flex items-center gap-2">
            <div className="h-1.5 w-28 overflow-hidden rounded-full bg-[var(--bg-canvas)]">
              <div
                className="h-full bg-[var(--accent-amber)] transition-all"
                style={{ width: `${pct}%` }}
              />
            </div>
            <span className="text-[11px] text-[var(--text-secondary)]">
              {jobProgress.message}
            </span>
            {jobProgress.current < jobProgress.total && (
              <button
                type="button"
                onClick={() => onCancelJob(jobProgress.jobId)}
                className="flex items-center gap-1 rounded border border-[var(--danger-border)] bg-[var(--danger-bg)] px-1.5 py-0.5 text-[11px] text-[var(--danger-text)]"
              >
                <XCircle className="h-3 w-3" />
                Batal
              </button>
            )}
          </div>
        )}

        {statusMessage && (
          <span
            role="status"
            aria-live="polite"
            className={`max-w-md truncate ${
              statusIsError
                ? "text-[var(--danger-text)]"
                : "text-[var(--text-secondary)]"
            }`}
          >
            {statusMessage}
          </span>
        )}
      </div>
    </footer>
  );
}
