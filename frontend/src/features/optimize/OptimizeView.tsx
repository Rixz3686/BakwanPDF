import { useState } from "react";
import { FileArchive, FileOutput, FolderInput } from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import type {
  CompressPreset,
  CompressReport,
  ImageExportFormat,
} from "../../types/bakwan";

interface OptimizeViewProps {
  onNotify: (msg: string, isError?: boolean) => void;
}

export function OptimizeView({ onNotify }: OptimizeViewProps) {
  const [tab, setTab] = useState<"compress" | "convert">("compress");
  const [inputPath, setInputPath] = useState("");
  const [preset, setPreset] = useState<CompressPreset>("ebook");
  const [dpi, setDpi] = useState(150);
  const [quality, setQuality] = useState(75);
  const [grayscale, setGrayscale] = useState(false);
  const [removeMeta, setRemoveMeta] = useState(false);
  const [report, setReport] = useState<CompressReport | null>(null);

  const [convFormat, setConvFormat] = useState<"png" | "jpg" | "tiff" | "txt" | "html" | "docx">("png");
  const [convDpi, setConvDpi] = useState(150);
  const [busy, setBusy] = useState(false);

  const pickPdf = async () => {
    const p = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof p === "string") setInputPath(p);
  };

  const handleCompress = async () => {
    if (!inputPath) return;
    const out = await save({
      defaultPath: defaultBakwanFileName("pdf"),
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (!out) return;
    setBusy(true);
    try {
      const res = await tauriApi.pdfCompress(inputPath, out, {
        preset,
        targetDpi: dpi,
        jpegQuality: quality,
        grayscale,
        removeMetadata: removeMeta,
        losslessStreams: true,
      });
      setReport(res);
      onNotify(`Kompresi selesai: hemat ${res.savedPercent.toFixed(1)}%`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusy(false);
    }
  };

  const handleConvert = async () => {
    if (!inputPath) return;
    setBusy(true);
    try {
      if (convFormat === "png" || convFormat === "jpg" || convFormat === "tiff") {
        const dir = await open({ directory: true });
        if (!dir || Array.isArray(dir)) return;
        const files = await tauriApi.pdfConvertToImages(
          inputPath,
          dir,
          convFormat as ImageExportFormat,
          convDpi,
        );
        onNotify(`Berhasil konversi ${files.length} gambar ${convFormat.toUpperCase()}`);
      } else {
        const out = await save({
          defaultPath: defaultBakwanFileName(convFormat),
          filters: [{ name: convFormat.toUpperCase(), extensions: [convFormat] }],
        });
        if (!out) return;
        if (convFormat === "txt") await tauriApi.pdfConvertToText(inputPath, out);
        else if (convFormat === "html") await tauriApi.pdfConvertToHtml(inputPath, out);
        else await tauriApi.pdfConvertToDocx(inputPath, out);
        onNotify(`Berhasil konversi ke ${out}`);
      }
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-1 flex-col gap-4 overflow-y-auto bg-[var(--bg-canvas)] p-6 text-xs">
      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={() => setTab("compress")}
          className={`flex items-center gap-1.5 rounded-md px-3 py-1.5 font-semibold ${
            tab === "compress"
              ? "bg-[var(--accent-amber)] text-[var(--accent-text)]"
              : "border border-[var(--border-passive)] bg-[var(--bg-panel)]"
          }`}
        >
          <FileArchive className="h-3.5 w-3.5" />
          Kompres PDF
        </button>
        <button
          type="button"
          onClick={() => setTab("convert")}
          className={`flex items-center gap-1.5 rounded-md px-3 py-1.5 font-semibold ${
            tab === "convert"
              ? "bg-[var(--accent-amber)] text-[var(--accent-text)]"
              : "border border-[var(--border-passive)] bg-[var(--bg-panel)]"
          }`}
        >
          <FileOutput className="h-3.5 w-3.5" />
          Konversi PDF
        </button>
      </div>

      <div className="flex items-center gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
        <button
          type="button"
          onClick={pickPdf}
          className="flex items-center gap-1.5 rounded-md bg-[var(--bg-elevated)] px-3 py-1.5 font-medium"
        >
          <FolderInput className="h-3.5 w-3.5" />
          Pilih PDF
        </button>
        <span className="truncate text-[var(--text-secondary)]">
          {inputPath || "Belum ada PDF dipilih"}
        </span>
      </div>

      {tab === "compress" ? (
        <div className="grid max-w-2xl gap-4 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <div className="flex flex-wrap gap-2">
            {(["screen", "ebook", "printer", "custom"] as CompressPreset[]).map((p) => (
              <button
                key={p}
                type="button"
                onClick={() => setPreset(p)}
                className={`rounded-md border px-3 py-1.5 capitalize ${
                  preset === p
                    ? "border-[var(--accent-amber)] bg-[var(--accent-amber)] font-semibold text-[var(--accent-text)]"
                    : "border-[var(--border-passive)] bg-[var(--bg-elevated)]"
                }`}
              >
                {p}
              </button>
            ))}
          </div>

          {preset === "custom" && (
            <div className="grid grid-cols-2 gap-3">
              <label className="flex flex-col gap-1">
                <span>Target DPI ({dpi})</span>
                <input type="range" min={50} max={300} step={10} value={dpi} onChange={(e) => setDpi(Number(e.target.value))} />
              </label>
              <label className="flex flex-col gap-1">
                <span>Kualitas JPEG ({quality}%)</span>
                <input type="range" min={20} max={95} step={5} value={quality} onChange={(e) => setQuality(Number(e.target.value))} />
              </label>
            </div>
          )}

          <label className="flex items-center gap-2">
            <input type="checkbox" checked={grayscale} onChange={(e) => setGrayscale(e.target.checked)} />
            Konversi gambar ke Grayscale
          </label>
          <label className="flex items-center gap-2">
            <input type="checkbox" checked={removeMeta} onChange={(e) => setRemoveMeta(e.target.checked)} />
            Hapus metadata PDF
          </label>

          <button
            type="button"
            disabled={!inputPath || busy}
            onClick={handleCompress}
            className="w-fit rounded-md bg-[var(--accent-amber)] px-4 py-2 font-semibold text-[var(--accent-text)] disabled:opacity-40"
          >
            {busy ? "Memproses..." : "Kompres & Simpan PDF"}
          </button>

          {report && (
            <div className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] p-3">
              <p className="font-semibold text-[var(--accent-amber)]">
                Hemat {report.savedPercent.toFixed(1)}% ({report.imagesRecompressed} gambar dikompres)
              </p>
              <p className="text-[var(--text-secondary)]">
                Sebelum: {(report.originalBytes / 1024).toFixed(1)} KB → Sesudah: {(report.compressedBytes / 1024).toFixed(1)} KB
              </p>
            </div>
          )}
        </div>
      ) : (
        <div className="grid max-w-2xl gap-4 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <div className="flex flex-wrap gap-2">
            {(["png", "jpg", "tiff", "txt", "html", "docx"] as const).map((fmt) => (
              <button
                key={fmt}
                type="button"
                onClick={() => setConvFormat(fmt)}
                className={`rounded-md border px-3 py-1.5 uppercase ${
                  convFormat === fmt
                    ? "border-[var(--accent-amber)] bg-[var(--accent-amber)] font-semibold text-[var(--accent-text)]"
                    : "border-[var(--border-passive)] bg-[var(--bg-elevated)]"
                }`}
              >
                PDF → {fmt}
              </button>
            ))}
          </div>

          {(convFormat === "png" || convFormat === "jpg" || convFormat === "tiff") && (
            <label className="flex flex-col gap-1">
              <span>Resolusi Render ({convDpi} DPI)</span>
              <input type="range" min={72} max={300} step={12} value={convDpi} onChange={(e) => setConvDpi(Number(e.target.value))} />
            </label>
          )}

          <button
            type="button"
            disabled={!inputPath || busy}
            onClick={handleConvert}
            className="w-fit rounded-md bg-[var(--accent-amber)] px-4 py-2 font-semibold text-[var(--accent-text)] disabled:opacity-40"
          >
            {busy ? "Mengonversi..." : `Ekspor ke ${convFormat.toUpperCase()}`}
          </button>
        </div>
      )}
    </div>
  );
}
