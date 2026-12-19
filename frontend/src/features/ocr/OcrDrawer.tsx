import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, Copy, FileText, Loader2, Save, X } from "lucide-react";
import { save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import type { OcrEngineStatus, ToolkitPageDto } from "../../types/bakwan";

interface OcrDrawerProps {
  page: ToolkitPageDto | null;
  pageNumber: number;
  allPages?: ToolkitPageDto[];
  ocrStatus: OcrEngineStatus | null;
  defaultLang?: string;
  onSelectPage?: (index: number) => void;
  onClose: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

type OcrActionKind = "single" | "batch" | "docx" | "searchable_pdf" | null;

export function OcrDrawer({
  page,
  pageNumber,
  allPages,
  ocrStatus,
  defaultLang,
  onSelectPage,
  onClose,
  onNotify,
}: OcrDrawerProps) {
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [activeAction, setActiveAction] = useState<OcrActionKind>(null);
  const [text, setText] = useState("");
  const [batchPageTexts, setBatchPageTexts] = useState<Record<number, string>>({});
  const [engineUsed, setEngineUsed] = useState<string | null>(null);
  const [confidence, setConfidence] = useState<number | null>(null);
  const [detectedLang, setDetectedLang] = useState<string | null>(null);
  const [tables, setTables] = useState<string[][][]>([]);
  const [mode, setMode] = useState<"auto" | "pdfium" | "windows_ocr" | "tesseract">("auto");
  const [lang, setLang] = useState(defaultLang || "eng");

  useEffect(() => {
    if (defaultLang) setLang(defaultLang);
  }, [defaultLang]);

  const busy = activeAction !== null;

  useEffect(() => {
    if (!page) return;
    let active = true;
    let objectUrl: string | null = null;
    setLoadingPreview(true);
    setPreviewUrl(null);
    setText("");
    setBatchPageTexts({});
    setEngineUsed(null);
    setConfidence(null);
    setDetectedLang(null);
    setTables([]);

    tauriApi
      .toolkitRenderPageUrl(page.sourceId, page.sourcePageIndex, 1200)
      .then((url) => {
        if (!active) {
          URL.revokeObjectURL(url);
          return;
        }
        objectUrl = url;
        setPreviewUrl(url);
      })
      .catch((err) => {
        if (active) onNotify(String(err), true);
      })
      .finally(() => {
        if (active) setLoadingPreview(false);
      });

    return () => {
      active = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [page, onNotify]);

  useEffect(() => {
    if (!page) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [page, onClose]);

  if (!page) return null;

  const handleExtract = async () => {
    setActiveAction("single");
    try {
      const res = await tauriApi.ocrExtractDetailed(
        page.sourceId,
        page.sourcePageIndex,
        mode,
        lang,
        true,
      );
      setText(res.text);
      setBatchPageTexts({});
      setEngineUsed(res.engineUsed);
      setConfidence(res.confidence);
      setDetectedLang(res.detectedLang);
      setTables(res.tables);
      onNotify(
        res.text.trim()
          ? `Teks halaman ${pageNumber} diekstrak (${res.engineUsed})`
          : `Halaman ${pageNumber} tidak memiliki teks terdeteksi`,
      );
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setActiveAction(null);
    }
  };

  const handleExportDocx = async () => {
    if (!text) return;
    setActiveAction("docx");
    try {
      const out = await save({
        defaultPath: defaultBakwanFileName("docx"),
        filters: [{ name: "Word Document", extensions: ["docx"] }],
      });
      if (!out) return;
      await tauriApi.ocrExportDocx([text], out);
      onNotify(`DOCX disimpan ke ${out}`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setActiveAction(null);
    }
  };

  const handleExportSearchablePdf = async () => {
    if (!text) return;
    setActiveAction("searchable_pdf");
    try {
      const out = await save({
        defaultPath: defaultBakwanFileName("pdf"),
        filters: [{ name: "PDF", extensions: ["pdf"] }],
      });
      if (!out) return;
      const sameSource = (allPages ?? [page]).filter((p) => p.sourceId === page.sourceId);
      const totalLen = Math.max(page.sourcePageIndex, ...sameSource.map((p) => p.sourcePageIndex)) + 1;
      const hasBatch = Object.keys(batchPageTexts).length > 0;
      const pagesText = Array.from({ length: totalLen }, (_, i) =>
        hasBatch ? (batchPageTexts[i] ?? "") : i === page.sourcePageIndex ? text : "",
      );
      await tauriApi.ocrExportSearchablePdf(page.sourceId, pagesText, out);
      onNotify(`Searchable PDF disimpan ke ${out}`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setActiveAction(null);
    }
  };

  const handleBatchExtract = async () => {
    const sameSource = (allPages ?? []).filter((p) => p.sourceId === page.sourceId);
    const indices =
      sameSource.length > 0
        ? sameSource.map((p) => p.sourcePageIndex)
        : [page.sourcePageIndex];
    setActiveAction("batch");
    try {
      const results = await tauriApi.ocrExtractPdfBatch(
        page.sourceId,
        indices,
        mode,
        lang,
      );
      const byPage: Record<number, string> = {};
      for (const r of results) {
        byPage[r.pageIndex] = r.text;
      }
      setBatchPageTexts(byPage);
      const combined = results
        .map((r) => `--- Halaman ${r.pageIndex + 1} (${r.engineUsed}) ---\n${r.text}`)
        .join("\n\n");
      setText(combined);
      setEngineUsed(`batch (${results.length} hal)`);
      setConfidence(null);
      setDetectedLang(null);
      setTables([]);
      onNotify(`Ekstraksi batch selesai (${results.length} halaman)`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setActiveAction(null);
    }
  };

  const handleCopy = async () => {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      onNotify("Teks disalin ke clipboard");
    } catch (err) {
      onNotify(`Gagal menyalin teks: ${String(err)}`, true);
    }
  };

  const handleSaveTxt = async () => {
    if (!text) return;
    try {
      const out = await save({
        defaultPath: defaultBakwanFileName("txt"),
        filters: [{ name: "Text", extensions: ["txt"] }],
      });
      if (!out) return;
      await tauriApi.saveTextFile(out, text);
      onNotify(`Teks disimpan ke ${out}`);
    } catch (err) {
      onNotify(`Gagal menyimpan file: ${String(err)}`, true);
    }
  };

  const progressLabel =
    activeAction === "single"
      ? `Memproses OCR halaman ${pageNumber}...`
      : activeAction === "batch"
        ? "Memproses OCR semua halaman..."
        : activeAction === "docx"
          ? "Menyimpan dokumen DOCX..."
          : activeAction === "searchable_pdf"
            ? "Membuat Searchable PDF..."
            : null;

  return (
    <aside
      role="dialog"
      aria-modal="true"
      aria-label={`Pratinjau & OCR Halaman ${pageNumber}`}
      className="fixed inset-y-0 right-0 z-40 flex w-[560px] max-w-full flex-col border-l border-[var(--border-passive)] bg-[var(--bg-panel)] shadow-2xl"
    >
      <div className="flex shrink-0 items-center justify-between border-b border-[var(--border-passive)] px-4 py-3">
        <div className="min-w-0 pr-2">
          <h3 className="truncate text-sm font-semibold text-[var(--text-primary)]">
            Pratinjau & OCR — Halaman {pageNumber}
          </h3>
          <p className="truncate text-xs text-[var(--text-secondary)]">
            {page.sourceName} (Hal. {page.sourcePageIndex + 1})
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {onSelectPage && allPages && allPages.length > 1 && (
            <>
              <button
                type="button"
                aria-label="Halaman sebelumnya"
                disabled={pageNumber <= 1}
                onClick={() => onSelectPage(Math.max(0, pageNumber - 2))}
                className="rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] p-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-35"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                aria-label="Halaman berikutnya"
                disabled={pageNumber >= allPages.length}
                onClick={() => onSelectPage(Math.min(allPages.length - 1, pageNumber))}
                className="rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] p-1 text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-35"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </>
          )}
          <button
            type="button"
            aria-label="Tutup panel OCR"
            onClick={onClose}
            className="rounded-md p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      <div className="flex flex-1 flex-col gap-3 overflow-hidden p-4">
        <div className="flex h-[38%] min-h-[150px] shrink-0 items-center justify-center overflow-auto rounded-lg border border-[var(--border-passive)] bg-[var(--bg-canvas)] p-2">
          {loadingPreview ? (
            <Loader2 className="h-6 w-6 animate-spin text-[var(--accent-amber)]" />
          ) : previewUrl ? (
            <img
              src={previewUrl}
              alt={`Halaman ${pageNumber}`}
              style={{ transform: `rotate(${page.rotationDeg}deg)` }}
              className="max-h-full max-w-full object-contain shadow"
            />
          ) : (
            <span className="text-xs text-[var(--text-secondary)]">
              Preview tidak tersedia
            </span>
          )}
        </div>

        <div className="flex min-h-0 flex-1 flex-col gap-2">
          <div className="flex shrink-0 items-center gap-2">
            <select
              value={mode}
              disabled={busy}
              onChange={(e) =>
                setMode(e.target.value as "auto" | "pdfium" | "windows_ocr" | "tesseract")
              }
              className="min-w-0 flex-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1.5 text-xs text-[var(--text-primary)] disabled:opacity-50"
            >
              <option value="auto">Auto (PDFium → OCR)</option>
              <option value="pdfium">PDFium Text Layer</option>
              <option
                value="windows_ocr"
                disabled={!ocrStatus?.windowsOcrAvailable}
              >
                Windows OCR (Bawaan)
                {ocrStatus?.windowsOcrAvailable ? "" : " (Tidak Tersedia)"}
              </option>
              <option
                value="tesseract"
                disabled={!ocrStatus?.tesseractAvailable}
              >
                Tesseract OCR
                {ocrStatus?.tesseractAvailable ? "" : " (Opsional · Belum Terinstall)"}
              </option>
            </select>

            {ocrStatus?.tesseractAvailable && (
              <select
                value={lang}
                disabled={busy}
                onChange={(e) => setLang(e.target.value)}
                className="shrink-0 rounded-md border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1.5 text-xs text-[var(--text-primary)] disabled:opacity-50"
              >
                {(ocrStatus.availableLanguages.length > 0
                  ? ocrStatus.availableLanguages
                  : ["eng", "ind"]
                ).map((l) => (
                  <option key={l} value={l}>
                    {l}
                  </option>
                ))}
              </select>
            )}

            <button
              type="button"
              disabled={busy}
              onClick={handleExtract}
              className="flex shrink-0 whitespace-nowrap items-center gap-1.5 rounded-md bg-[var(--accent-amber)] px-3 py-1.5 text-xs font-semibold text-[var(--accent-text)] hover:bg-[var(--accent-amber-hover)] disabled:opacity-50"
            >
              {activeAction === "single" ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <FileText className="h-3.5 w-3.5" />
              )}
              Ekstrak Teks
            </button>

            <button
              type="button"
              disabled={busy}
              onClick={handleBatchExtract}
              className="flex shrink-0 whitespace-nowrap items-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-50"
            >
              {activeAction === "batch" && (
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-amber)]" />
              )}
              Semua Hal
            </button>
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-1.5">
            <button
              type="button"
              disabled={!text || busy}
              onClick={handleCopy}
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              <Copy className="h-3.5 w-3.5" />
              Salin
            </button>
            <button
              type="button"
              disabled={!text || busy}
              onClick={handleSaveTxt}
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              <Save className="h-3.5 w-3.5" />
              .txt
            </button>
            <button
              type="button"
              disabled={!text || busy}
              onClick={handleExportDocx}
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              {activeAction === "docx" && (
                <Loader2 className="h-3 w-3 animate-spin text-[var(--accent-amber)]" />
              )}
              .docx
            </button>
            <button
              type="button"
              disabled={!text || busy}
              onClick={handleExportSearchablePdf}
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              {activeAction === "searchable_pdf" && (
                <Loader2 className="h-3 w-3 animate-spin text-[var(--accent-amber)]" />
              )}
              PDF Cari
            </button>
          </div>

          {progressLabel && (
            <div className="flex shrink-0 items-center gap-2 rounded-md border border-[var(--accent-amber)]/40 bg-[var(--bg-elevated)] px-2.5 py-1.5 text-xs text-[var(--text-primary)]">
              <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-[var(--accent-amber)]" />
              <span>{progressLabel}</span>
            </div>
          )}

          {engineUsed && (
            <div className="shrink-0 truncate text-[11px] leading-snug text-[var(--text-secondary)]">
              Sumber teks: {engineUsed}
              {confidence !== null ? ` · Akurasi: ${confidence.toFixed(0)}%` : ""}
              {detectedLang ? ` · Bahasa: ${detectedLang}` : ""}
              {tables.length > 0 ? ` · ${tables[0].length} baris tabel` : ""}
            </div>
          )}

          <textarea
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Klik 'Ekstrak Teks' untuk membaca teks PDF atau menjalankan OCR..."
            className="min-h-0 flex-1 resize-none rounded-lg border border-[var(--border-passive)] bg-[var(--bg-canvas)] p-3 font-mono text-xs text-[var(--text-primary)] focus:border-[var(--border-active)] focus:outline-none"
          />
        </div>
      </div>
    </aside>
  );
}
