import { useState } from "react";
import { FolderInput, Play, RotateCcw } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import type { BatchItemResult, BatchTaskInput } from "../../types/bakwan";

interface BatchViewProps {
  onNotify: (msg: string, isError?: boolean) => void;
}

export function BatchView({ onNotify }: BatchViewProps) {
  const [operation, setOperation] = useState<BatchTaskInput["operation"]>("compress");
  const [paths, setPaths] = useState<string[]>([]);
  const [outDir, setOutDir] = useState("");
  const [paramText, setParamText] = useState("");
  const [results, setResults] = useState<BatchItemResult[]>([]);
  const [running, setRunning] = useState(false);

  const pickFiles = async () => {
    const picked = await open({
      multiple: true,
      filters: [
        operation === "enhance"
          ? { name: "Images", extensions: ["jpg", "jpeg", "png", "webp"] }
          : { name: "PDF", extensions: ["pdf"] },
      ],
    });
    if (!picked) return;
    setPaths(Array.isArray(picked) ? picked : [picked]);
  };

  const pickOutDir = async () => {
    const dir = await open({ directory: true });
    if (typeof dir === "string") setOutDir(dir);
  };

  const runBatch = async (targetPaths: string[]) => {
    if (targetPaths.length === 0 || !outDir) return;
    setRunning(true);
    try {
      const res = await tauriApi.batchRun({
        operation,
        paths: targetPaths,
        outDir,
        paramText: paramText || undefined,
      });
      setResults(res);
      const ok = res.filter((r) => r.ok).length;
      onNotify(`Batch selesai: ${ok}/${res.length} berhasil`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setRunning(false);
    }
  };

  const failedPaths = results.filter((r) => !r.ok).map((r) => r.inputPath);

  return (
    <div className="flex flex-1 flex-col gap-4 overflow-y-auto bg-[var(--bg-canvas)] p-6 text-xs">
      <div className="grid max-w-3xl gap-3 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
        <div className="flex flex-wrap items-center gap-2">
          <select
            value={operation}
            disabled={running}
            onChange={(e) => {
              const nextOp = e.target.value as BatchTaskInput["operation"];
              if ((operation === "enhance") !== (nextOp === "enhance")) {
                setPaths([]);
                setResults([]);
              }
              setOperation(nextOp);
            }}
            className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
          >
            <option value="compress">Batch Kompres PDF</option>
            <option value="convert_images">Batch PDF → PNG</option>
            <option value="convert_txt">Batch PDF → TXT</option>
            <option value="convert_docx">Batch PDF → DOCX</option>
            <option value="ocr">Batch OCR Teks</option>
            <option value="watermark">Batch Watermark</option>
            <option value="rename">Batch Rename</option>
            <option value="enhance">Batch Enhance Gambar</option>
          </select>

          <button type="button" onClick={pickFiles} className="flex items-center gap-1 rounded bg-[var(--bg-elevated)] px-3 py-1.5">
            <FolderInput className="h-3.5 w-3.5" />
            Pilih File ({paths.length})
          </button>

          <button type="button" onClick={pickOutDir} className="flex items-center gap-1 rounded bg-[var(--bg-elevated)] px-3 py-1.5">
            <FolderInput className="h-3.5 w-3.5" />
            Folder Output
          </button>
        </div>

        {(operation === "watermark" || operation === "rename") && (
          <input
            value={paramText}
            onChange={(e) => setParamText(e.target.value)}
            placeholder={operation === "watermark" ? "Teks watermark (default: CONFIDENTIAL)" : "Prefix nama file"}
            className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
          />
        )}

        <p className="text-[var(--text-secondary)]">Output: {outDir || "Belum dipilih"}</p>

        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={running || paths.length === 0 || !outDir}
            onClick={() => runBatch(paths)}
            className="flex items-center gap-1.5 rounded bg-[var(--accent-amber)] px-4 py-2 font-semibold text-[var(--accent-text)] disabled:opacity-40"
          >
            <Play className="h-3.5 w-3.5" />
            {running ? "Memproses..." : "Jalankan Antrian"}
          </button>
          {failedPaths.length > 0 && (
            <button
              type="button"
              disabled={running}
              onClick={() => runBatch(failedPaths)}
              className="flex items-center gap-1 rounded border border-[var(--danger-border)] bg-[var(--danger-bg)] px-3 py-2 text-[var(--danger-text)]"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              Ulangi Gagal ({failedPaths.length})
            </button>
          )}
        </div>
      </div>

      {results.length > 0 && (
        <div className="max-w-3xl rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          {results.map((r, i) => (
            <div key={i} className="flex items-center justify-between border-b border-[var(--border-passive)] py-1.5 last:border-0">
              <span className="truncate">{r.inputPath}</span>
              <span className={r.ok ? "text-emerald-400" : "text-[var(--danger-text)]"}>
                {r.ok ? "OK" : r.error ?? "Gagal"}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
