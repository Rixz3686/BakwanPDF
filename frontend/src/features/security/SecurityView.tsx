import { useRef, useState } from "react";
import { Eraser, FolderInput, Lock, ShieldCheck, Unlock } from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import type { PdfSecurityInfo } from "../../types/bakwan";

interface SecurityViewProps {
  onNotify: (msg: string, isError?: boolean) => void;
}

export function SecurityView({ onNotify }: SecurityViewProps) {
  const [inputPath, setInputPath] = useState("");
  const [userPass, setUserPass] = useState("");
  const [ownerPass, setOwnerPass] = useState("");
  const [allowPrint, setAllowPrint] = useState(true);
  const [allowCopy, setAllowCopy] = useState(false);
  const [allowModify, setAllowModify] = useState(false);
  const [unlockPass, setUnlockPass] = useState("");
  const [redactPage, setRedactPage] = useState(0);
  const [redactRect, setRedactRect] = useState({ x: 0.1, y: 0.1, w: 0.4, h: 0.15 });
  const [secInfo, setSecInfo] = useState<PdfSecurityInfo | null>(null);

  const inspectReqIdRef = useRef(0);

  const pickPdf = async () => {
    const p = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof p === "string") {
      const reqId = ++inspectReqIdRef.current;
      setInputPath(p);
      setSecInfo(null);
      tauriApi
        .pdfInspectSecurity(p)
        .then((info) => {
          if (reqId === inspectReqIdRef.current) setSecInfo(info);
        })
        .catch((e) => {
          if (reqId !== inspectReqIdRef.current) return;
          setSecInfo(null);
          onNotify(String(e), true);
        });
    }
  };

  const handleEncrypt = async () => {
    if (!inputPath || !userPass) return;
    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!out) return;
    try {
      await tauriApi.pdfEncrypt(inputPath, out, userPass, ownerPass, allowPrint, allowCopy, allowModify);
      onNotify(`PDF dienkripsi: ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleDecrypt = async () => {
    if (!inputPath || !unlockPass) return;
    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!out) return;
    try {
      await tauriApi.pdfDecrypt(inputPath, out, unlockPass);
      onNotify(`Password dihapus: ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleStripMeta = async () => {
    if (!inputPath) return;
    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!out) return;
    try {
      await tauriApi.pdfRemoveMetadata(inputPath, out);
      onNotify(`Metadata dibersihkan: ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleRedact = async () => {
    if (!inputPath) return;
    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!out) return;
    try {
      await tauriApi.pdfRedact(inputPath, out, [
        {
          pageIndex: redactPage,
          xNorm: redactRect.x,
          yNorm: redactRect.y,
          wNorm: redactRect.w,
          hNorm: redactRect.h,
        },
      ]);
      onNotify(`Redaksi permanen diterapkan: ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  return (
    <div className="flex flex-1 flex-col gap-4 overflow-y-auto bg-[var(--bg-canvas)] p-6 text-xs">
      <div className="flex items-center gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
        <button type="button" onClick={pickPdf} className="flex items-center gap-1.5 rounded-md bg-[var(--bg-elevated)] px-3 py-1.5 font-medium">
          <FolderInput className="h-3.5 w-3.5" />
          Pilih PDF
        </button>
        <span className="truncate text-[var(--text-secondary)]">{inputPath || "Belum ada PDF dipilih"}</span>
      </div>

      {secInfo && (
        <div className="flex flex-wrap items-center gap-4 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          <span className="flex items-center gap-1 font-semibold">
            <ShieldCheck className="h-4 w-4 text-[var(--accent-amber)]" />
            Status: {secInfo.isEncrypted ? "Terenkripsi" : "Terbuka"}
          </span>
          <span>Tanda Tangan Digital: {secInfo.hasSignatureFields ? "Ada" : "Tidak ada"}</span>
          <span>Versi PDF: {secInfo.pdfVersion}</span>
          <span>Halaman: {secInfo.pageCount}</span>
        </div>
      )}

      <div className="grid gap-4 lg:grid-cols-2">
        <div className="flex flex-col gap-2.5 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold">
            <Lock className="h-4 w-4 text-[var(--accent-amber)]" />
            Enkripsi & Izin PDF
          </h3>
          <input type="password" placeholder="Password Buka PDF (User)" value={userPass} onChange={(e) => setUserPass(e.target.value)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5" />
          <input type="password" placeholder="Password Pemilik (Owner, opsional)" value={ownerPass} onChange={(e) => setOwnerPass(e.target.value)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5" />
          <div className="flex flex-wrap gap-3">
            <label className="flex items-center gap-1"><input type="checkbox" checked={allowPrint} onChange={(e) => setAllowPrint(e.target.checked)} /> Izinkan Print</label>
            <label className="flex items-center gap-1"><input type="checkbox" checked={allowCopy} onChange={(e) => setAllowCopy(e.target.checked)} /> Izinkan Copy</label>
            <label className="flex items-center gap-1"><input type="checkbox" checked={allowModify} onChange={(e) => setAllowModify(e.target.checked)} /> Izinkan Edit</label>
          </div>
          <button type="button" disabled={!inputPath || !userPass} onClick={handleEncrypt} className="w-fit rounded bg-[var(--accent-amber)] px-3 py-1.5 font-semibold text-[var(--accent-text)] disabled:opacity-40">
            Enkripsi PDF
          </button>
        </div>

        <div className="flex flex-col gap-2.5 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold">
            <Unlock className="h-4 w-4 text-[var(--accent-amber)]" />
            Hapus Password & Metadata
          </h3>
          <input type="password" placeholder="Password PDF saat ini" value={unlockPass} onChange={(e) => setUnlockPass(e.target.value)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5" />
          <div className="flex flex-wrap gap-2">
            <button type="button" disabled={!inputPath || !unlockPass} onClick={handleDecrypt} className="rounded bg-[var(--bg-elevated)] px-3 py-1.5 font-medium disabled:opacity-40">
              Hapus Password
            </button>
            <button type="button" disabled={!inputPath} onClick={handleStripMeta} className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-3 py-1.5 font-medium disabled:opacity-40">
              Hapus Metadata (/Info & XMP)
            </button>
          </div>
        </div>

        <div className="flex flex-col gap-2.5 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 lg:col-span-2">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold">
            <Eraser className="h-4 w-4 text-[var(--danger-text)]" />
            Redaksi Permanen (Burn-In)
          </h3>
          <div className="grid grid-cols-5 gap-2">
            <label className="flex flex-col gap-1">Halaman (0-idx)<input type="number" min={0} value={redactPage} onChange={(e) => setRedactPage(Number(e.target.value) || 0)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
            <label className="flex flex-col gap-1">X (0-1)<input type="number" step={0.05} min={0} max={1} value={redactRect.x} onChange={(e) => setRedactRect({ ...redactRect, x: Number(e.target.value) })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
            <label className="flex flex-col gap-1">Y (0-1)<input type="number" step={0.05} min={0} max={1} value={redactRect.y} onChange={(e) => setRedactRect({ ...redactRect, y: Number(e.target.value) })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
            <label className="flex flex-col gap-1">Lebar<input type="number" step={0.05} min={0.05} max={1} value={redactRect.w} onChange={(e) => setRedactRect({ ...redactRect, w: Number(e.target.value) })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
            <label className="flex flex-col gap-1">Tinggi<input type="number" step={0.05} min={0.05} max={1} value={redactRect.h} onChange={(e) => setRedactRect({ ...redactRect, h: Number(e.target.value) })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
          </div>
          <button type="button" disabled={!inputPath} onClick={handleRedact} className="w-fit rounded bg-[var(--danger-bg)] border border-[var(--danger-border)] px-3 py-1.5 font-semibold text-[var(--danger-text)] disabled:opacity-40">
            Terapkan Redaksi Permanen
          </button>
        </div>
      </div>
    </div>
  );
}
