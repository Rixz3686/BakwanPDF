import { useEffect, useRef, useState } from "react";
import { BookCopy, FileDiff, Grid, QrCode, Sparkles } from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import type { DocumentClassification, PdfCompareResult } from "../../types/bakwan";

interface ToolsViewProps {
  onNotify: (msg: string, isError?: boolean) => void;
}

export function ToolsView({ onNotify }: ToolsViewProps) {
  const [qrResults, setQrResults] = useState<string[]>([]);
  const [classification, setClassification] = useState<DocumentClassification | null>(null);
  const [compareRes, setCompareRes] = useState<PdfCompareResult | null>(null);
  const [compareDiffUrl, setCompareDiffUrl] = useState<string | null>(null);
  const compareDiffUrlRef = useRef<string | null>(null);
  const mountedRef = useRef(true);
  const compareReqIdRef = useRef(0);

  useEffect(() => {
    compareDiffUrlRef.current = compareDiffUrl;
  }, [compareDiffUrl]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (compareDiffUrlRef.current) URL.revokeObjectURL(compareDiffUrlRef.current);
    };
  }, []);

  const handleScanQr = async () => {
    const p = await open({ multiple: false, filters: [{ name: "Docs", extensions: ["pdf", "png", "jpg", "jpeg", "webp"] }] });
    if (typeof p !== "string") return;
    try {
      const codes = await tauriApi.toolsScanQr(p, 0);
      setQrResults(codes);
      onNotify(codes.length > 0 ? `Ditemukan ${codes.length} QR code` : "Tidak ada QR code terdeteksi");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleClassify = async () => {
    const p = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof p !== "string") return;
    try {
      const cls = await tauriApi.toolsClassifyDocument(p);
      setClassification(cls);
      onNotify(`Kategori: ${cls.category}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleContactSheet = async () => {
    const imgs = await open({ multiple: true, filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }] });
    if (!imgs) return;
    const list = Array.isArray(imgs) ? imgs : [imgs];
    const out = await save({ defaultPath: defaultBakwanFileName("png"), filters: [{ name: "PNG", extensions: ["png"] }] });
    if (!out) return;
    try {
      await tauriApi.toolsContactSheet(list, 3, 4, out);
      onNotify(`Contact sheet disimpan ke ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleCompare = async () => {
    const a = await open({ multiple: false, title: "Pilih PDF A", filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof a !== "string") return;
    const b = await open({ multiple: false, title: "Pilih PDF B", filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof b !== "string") return;
    const reqId = ++compareReqIdRef.current;
    try {
      const res = await tauriApi.toolsComparePdfs(a, b, 0);
      if (!mountedRef.current || reqId !== compareReqIdRef.current) return;
      setCompareRes(res);
      if (compareDiffUrlRef.current) URL.revokeObjectURL(compareDiffUrlRef.current);
      const blob = new Blob([new Uint8Array(res.diffPngBytes)], { type: "image/png" });
      const nextUrl = URL.createObjectURL(blob);
      compareDiffUrlRef.current = nextUrl;
      setCompareDiffUrl(nextUrl);
      onNotify(`Perbedaan visual: ${res.pixelDiffPercent.toFixed(2)}%`);
    } catch (e) {
      if (!mountedRef.current || reqId !== compareReqIdRef.current) return;
      onNotify(String(e), true);
    }
  };

  const handleBooklet = async () => {
    const inp = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof inp !== "string") return;
    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!out) return;
    try {
      await tauriApi.toolsImposeBooklet(inp, out);
      onNotify(`Booklet imposition disimpan ke ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  return (
    <div className="flex flex-1 flex-col gap-4 overflow-y-auto bg-[var(--bg-canvas)] p-6 text-xs">
      <div className="grid gap-3 md:grid-cols-2 lg:grid-cols-3">
        <div className="flex flex-col gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold"><QrCode className="h-4 w-4 text-[var(--accent-amber)]" /> Pembaca QR Code</h3>
          <button type="button" onClick={handleScanQr} className="w-fit rounded bg-[var(--accent-amber)] px-3 py-1.5 font-semibold text-[var(--accent-text)]">Scan QR</button>
          {qrResults.map((q, i) => <p key={i} className="break-all rounded bg-[var(--bg-canvas)] p-2 font-mono">{q}</p>)}
        </div>

        <div className="flex flex-col gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold"><Sparkles className="h-4 w-4 text-[var(--accent-amber)]" /> Klasifikasi & Saran Nama</h3>
          <button type="button" onClick={handleClassify} className="w-fit rounded bg-[var(--accent-amber)] px-3 py-1.5 font-semibold text-[var(--accent-text)]">Analisis PDF</button>
          {classification && (
            <div className="rounded bg-[var(--bg-canvas)] p-2">
              <p>Kategori: <strong>{classification.category}</strong></p>
              <p>Saran Nama: <code>{classification.suggestedFilename}</code></p>
            </div>
          )}
        </div>

        <div className="flex flex-col gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold"><Grid className="h-4 w-4 text-[var(--accent-amber)]" /> Contact Sheet & Booklet</h3>
          <div className="flex flex-wrap gap-2">
            <button type="button" onClick={handleContactSheet} className="rounded bg-[var(--bg-elevated)] px-3 py-1.5">Buat Contact Sheet</button>
            <button type="button" onClick={handleBooklet} className="flex items-center gap-1 rounded bg-[var(--bg-elevated)] px-3 py-1.5"><BookCopy className="h-3.5 w-3.5" /> Booklet PDF</button>
          </div>
        </div>
      </div>

      <div className="flex flex-col gap-3 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
        <div className="flex items-center justify-between">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold"><FileDiff className="h-4 w-4 text-[var(--accent-amber)]" /> Bandingkan 2 PDF</h3>
          <button type="button" onClick={handleCompare} className="rounded bg-[var(--accent-amber)] px-3 py-1.5 font-semibold text-[var(--accent-text)]">Pilih PDF A & B</button>
        </div>
        {compareRes && (
          <div className="grid gap-3 md:grid-cols-2">
            {compareDiffUrl && <img src={compareDiffUrl} alt="Visual Diff" className="max-h-80 rounded border border-[var(--border-passive)] object-contain" />}
            <div className="max-h-80 overflow-y-auto rounded bg-[var(--bg-canvas)] p-3 font-mono text-[11px]">
              <p className="mb-2 font-semibold text-[var(--accent-amber)]">Diff Pixel: {compareRes.pixelDiffPercent.toFixed(2)}%</p>
              {compareRes.textDiff.length === 0 ? <p>Teks halaman 1 identik.</p> : compareRes.textDiff.map((l, i) => <p key={i}>{l}</p>)}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
