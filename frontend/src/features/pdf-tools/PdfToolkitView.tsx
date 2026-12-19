import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  CopyPlus,
  Eye,
  FileOutput,
  FilePlus2,
  FolderInput,
  GripVertical,
  Info,
  RotateCcw,
  RotateCw,
  Scissors,
  Trash2,
} from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import type {
  OcrEngineStatus,
  PdfMetadataDto,
  SplitModePayload,
  ToolkitPageDto,
  ToolkitStateDto,
} from "../../types/bakwan";
import { OcrDrawer } from "../ocr/OcrDrawer";

interface PdfToolkitViewProps {
  toolkit: ToolkitStateDto;
  ocrStatus: OcrEngineStatus | null;
  ocrLang?: string;
  onUpdate: (next: ToolkitStateDto) => void;
  onSwitchToScanner: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

function PageThumb({ page }: { page: ToolkitPageDto }) {
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [visible, setVisible] = useState(false);
  const [retryTick, setRetryTick] = useState(0);
  const containerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = containerRef.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      setVisible(true);
      return;
    }
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setVisible(true);
          obs.disconnect();
        }
      },
      { rootMargin: "120px" },
    );
    obs.observe(el);
    return () => obs.disconnect();
  }, []);

  useEffect(() => {
    if (!visible) return;
    let active = true;
    let objectUrl: string | null = null;
    setFailed(false);
    tauriApi
      .toolkitRenderPageUrl(page.sourceId, page.sourcePageIndex, 280)
      .then((resUrl) => {
        if (!active) {
          URL.revokeObjectURL(resUrl);
          return;
        }
        objectUrl = resUrl;
        setUrl(resUrl);
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    return () => {
      active = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [visible, page.sourceId, page.sourcePageIndex, retryTick]);

  const rotatedQuarter = ((page.rotationDeg % 180) + 180) % 180 !== 0;

  return (
    <div
      ref={containerRef}
      className="flex h-44 w-full items-center justify-center overflow-hidden rounded bg-[var(--bg-canvas)]"
    >
      {failed ? (
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            setRetryTick((t) => t + 1);
          }}
          className="rounded border border-[var(--danger-border)] bg-[var(--danger-bg)] px-2 py-1 text-[11px] text-[var(--danger-text)]"
        >
          Gagal muat (Ulang)
        </button>
      ) : !url ? (
        <span className="text-xs text-[var(--text-secondary)]">Memuat...</span>
      ) : (
        <img
          src={url}
          alt={`${page.sourceName} #${page.sourcePageIndex + 1}`}
          loading="lazy"
          decoding="async"
          style={{ transform: `rotate(${page.rotationDeg}deg)` }}
          className={`${rotatedQuarter ? "max-h-36 max-w-36" : "max-h-44 max-w-full"} object-contain transition-transform`}
        />
      )}
    </div>
  );
}

export function PdfToolkitView({
  toolkit,
  ocrStatus,
  ocrLang,
  onUpdate,
  onSwitchToScanner,
  onNotify,
}: PdfToolkitViewProps) {
  const resolveTargetSource = () => {
    const firstSelectedPage =
      toolkit.selected.length > 0 ? toolkit.pages[toolkit.selected[0]] : undefined;
    if (firstSelectedPage) {
      const found = toolkit.sources.find((s) => s.id === firstSelectedPage.sourceId);
      if (found) return found;
    }
    return toolkit.sources[toolkit.sources.length - 1] ?? null;
  };

  const resolveSourcePageIndices = (sourceId: number): number[] => {
    const indices = toolkit.selected
      .map((i) => toolkit.pages[i])
      .filter((p): p is ToolkitPageDto => Boolean(p && p.sourceId === sourceId))
      .map((p) => p.sourcePageIndex);
    return Array.from(new Set(indices));
  };
  const [rangeText, setRangeText] = useState(toolkit.rangeInput);
  const [splitType, setSplitType] = useState<"everyN" | "ranges" | "explode">(
    "everyN",
  );
  const [everyN, setEveryN] = useState(1);
  const [splitRanges, setSplitRanges] = useState("1-2; 3-end");
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const [dropIdx, setDropIdx] = useState<number | null>(null);
  const dragBadgeRef = useRef<HTMLDivElement | null>(null);
  const pointerPosRef = useRef({ x: 0, y: 0 });
  const dragRafRef = useRef<number | null>(null);
  const [previewIdx, setPreviewIdx] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [metaModal, setMetaModal] = useState<{ name: string; meta: PdfMetadataDto } | null>(null);
  const [lastClickedIdx, setLastClickedIdx] = useState<number | null>(null);
  const [cropModal, setCropModal] = useState(false);
  const [cropMargins, setCropMargins] = useState<[number, number, number, number]>([20, 20, 20, 20]);
  const [resizeModal, setResizeModal] = useState(false);
  const [resizeDims, setResizeDims] = useState<[number, number]>([595.28, 841.89]);

  useEffect(() => {
    setRangeText(toolkit.rangeInput);
  }, [toolkit.rangeInput]);

  useEffect(() => {
    if (dragIdx === null) return;
    let activeDrop: number | null = dropIdx;

    const handleMove = (ev: PointerEvent) => {
      pointerPosRef.current = { x: ev.clientX, y: ev.clientY };
      if (dragRafRef.current === null) {
        dragRafRef.current = requestAnimationFrame(() => {
          dragRafRef.current = null;
          if (dragBadgeRef.current) {
            const { x, y } = pointerPosRef.current;
            dragBadgeRef.current.style.transform = `translate3d(${x + 12}px, ${y + 12}px, 0)`;
          }
        });
      }
      const el = document.elementFromPoint(ev.clientX, ev.clientY);
      const card = el?.closest("[data-toolkit-card-idx]") as HTMLElement | null;
      if (card) {
        const idx = Number(card.dataset.toolkitCardIdx);
        if (!Number.isNaN(idx)) {
          activeDrop = idx;
          setDropIdx(idx);
        }
      }
    };

    const handleUp = () => {
      if (dragRafRef.current !== null) {
        cancelAnimationFrame(dragRafRef.current);
        dragRafRef.current = null;
      }
      if (activeDrop !== null && activeDrop !== dragIdx) {
        tauriApi
          .toolkitReorderPage(dragIdx, activeDrop)
          .then(onUpdate)
          .catch((err) => onNotify(String(err), true));
      }
      setDragIdx(null);
      setDropIdx(null);
    };

    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", handleUp);
    window.addEventListener("pointercancel", handleUp);
    return () => {
      if (dragRafRef.current !== null) {
        cancelAnimationFrame(dragRafRef.current);
        dragRafRef.current = null;
      }
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", handleUp);
      window.removeEventListener("pointercancel", handleUp);
    };
  }, [dragIdx, dropIdx, onUpdate, onNotify]);

  const startPointerDrag = (e: React.PointerEvent, idx: number) => {
    e.preventDefault();
    e.stopPropagation();
    pointerPosRef.current = { x: e.clientX, y: e.clientY };
    setDragIdx(idx);
    setDropIdx(idx);
  };

  const handleImportPdf = async () => {
    const selected = await open({
      multiple: true,
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (!selected) return;
    const paths = Array.isArray(selected) ? selected : [selected];
    try {
      const next = await tauriApi.toolkitImportPdfs(paths);
      onUpdate(next);
      onNotify(`Berhasil mengimpor ${paths.length} file PDF`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handlePreset = async (preset: string, expr?: string) => {
    try {
      const next = await tauriApi.toolkitSelectPreset(preset, expr);
      onUpdate(next);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleExportPdf = async (onlySelected: boolean) => {
    const outPath = await save({
      defaultPath: defaultBakwanFileName("pdf"),
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (!outPath) return;
    try {
      const msg = await tauriApi.toolkitExportPdf(outPath, onlySelected);
      onNotify(msg);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleSplit = async () => {
    const outDir = await open({ directory: true, multiple: false });
    if (!outDir || Array.isArray(outDir)) return;
    const mode: SplitModePayload =
      splitType === "everyN"
        ? { EveryN: Math.max(1, everyN) }
        : splitType === "ranges"
          ? { CustomRanges: splitRanges }
          : "ExplodeAll";
    try {
      const files = await tauriApi.toolkitSplitPdf(outDir, mode);
      onNotify(`PDF dipotong menjadi ${files.length} file`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const selectedSet = new Set(toolkit.selected);
  const previewPage =
    previewIdx !== null ? (toolkit.pages[previewIdx] ?? null) : null;

  return (
    <div className="flex flex-1 flex-col overflow-hidden">
      {/* Top action cards */}
      <section className="grid shrink-0 grid-cols-1 gap-2.5 border-b border-[var(--border-passive)] bg-[var(--bg-app)] p-3 lg:grid-cols-5">
        <div className="flex flex-col gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
            IMPORT & INPUT
          </span>
          <button
            type="button"
            onClick={handleImportPdf}
            className="flex items-center justify-center gap-1.5 rounded-md bg-[var(--accent-amber)] px-3 py-1.5 text-xs font-semibold text-[var(--accent-text)] hover:bg-[var(--accent-amber-hover)]"
          >
            <FolderInput className="h-3.5 w-3.5" />
            Import PDF
          </button>
          <button
            type="button"
            onClick={onSwitchToScanner}
            className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-3 py-1.5 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)]"
          >
            <FilePlus2 className="h-3.5 w-3.5" />
            Sisipkan Gambar Scan
          </button>
          {toolkit.sources.length > 0 && (
            <button
              type="button"
              onClick={() => {
                const src = resolveTargetSource();
                if (!src) return;
                tauriApi
                  .toolkitGetMetadata(src.id)
                  .then((meta) => setMetaModal({ name: src.name, meta }))
                  .catch((e) => onNotify(String(e), true));
              }}
              className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-3 py-1 text-[11px] text-[var(--text-secondary)] hover:border-[var(--border-active)] hover:text-[var(--text-primary)]"
            >
              <Info className="h-3.5 w-3.5" />
              Info Dokumen
            </button>
          )}
    </div>

        <div className="flex flex-col gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
            PILIH HALAMAN
          </span>
          <div className="flex flex-wrap gap-1">
            {[
              ["all", "Semua"],
              ["none", "Kosongkan"],
              ["invert", "Balik"],
              ["odd", "Ganjil"],
              ["even", "Genap"],
            ].map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => handlePreset(key)}
                className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1 text-[11px] text-[var(--text-primary)] hover:border-[var(--border-active)]"
              >
                {label}
              </button>
            ))}
    </div>
          <div className="flex items-center gap-1.5">
            <span className="text-[11px] text-[var(--text-secondary)]">
              Rentang
            </span>
            <input
              type="text"
              value={rangeText}
              onChange={(e) => setRangeText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") handlePreset("range", rangeText);
              }}
              onBlur={() => {
                if (rangeText !== toolkit.rangeInput) {
                  handlePreset("range", rangeText);
                }
              }}
              placeholder="1, 3-5, 8-end"
              className="min-w-0 flex-1 rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1 text-xs text-[var(--text-primary)] focus:border-[var(--border-active)] focus:outline-none"
            />
    </div>
    </div>

        <div className="flex flex-col gap-1.5 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
            OPERASI HALAMAN
          </span>
          <div className="flex gap-1">
            <button
              type="button"
              disabled={busy || toolkit.selected.length === 0}
              onClick={() => {
                setBusy(true);
                tauriApi
                  .toolkitRotateSelected(-90)
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true))
                  .finally(() => setBusy(false));
              }}
              className="flex flex-1 items-center justify-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              -90°
            </button>
            <button
              type="button"
              disabled={busy || toolkit.selected.length === 0}
              onClick={() => {
                setBusy(true);
                tauriApi
                  .toolkitRotateSelected(90)
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true))
                  .finally(() => setBusy(false));
              }}
              className="flex flex-1 items-center justify-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              <RotateCw className="h-3.5 w-3.5" />
              +90°
            </button>
    </div>
          <div className="flex flex-wrap gap-1">
            <button
              type="button"
              disabled={busy || toolkit.sources.length === 0}
              onClick={() => setCropModal(true)}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-0.5 text-[11px] disabled:opacity-40"
            >
              Crop
            </button>
            <button
              type="button"
              disabled={busy || toolkit.sources.length === 0}
              onClick={() => setResizeModal(true)}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-0.5 text-[11px] disabled:opacity-40"
            >
              Resize
            </button>
            <button
              type="button"
              disabled={busy || toolkit.sources.length === 0}
              onClick={async () => {
                if (busy) return;
                const src = resolveTargetSource();
                if (!src) return;
                setBusy(true);
                try {
                  const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                  if (!out) return;
                  await tauriApi.toolkitAddBlankPage(src.id, src.pageCount, 595.28, 841.89, out);
                  onNotify(`Halaman kosong ditambahkan ke ${out}`);
                } catch (e) {
                  onNotify(String(e), true);
                } finally {
                  setBusy(false);
                }
              }}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-0.5 text-[11px] disabled:opacity-40"
            >
              +Kosong
            </button>
            <button
              type="button"
              disabled={busy || toolkit.selected.length !== 1 || toolkit.sources.length === 0}
              onClick={async () => {
                const idx = toolkit.selected[0];
                const targetPage = idx !== undefined ? toolkit.pages[idx] : undefined;
                if (!targetPage || busy) return;
                setBusy(true);
                try {
                  const repl = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
                  if (typeof repl !== "string") return;
                  const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                  if (!out) return;
                  await tauriApi.toolkitReplacePage(targetPage.sourceId, targetPage.sourcePageIndex, repl, 0, out);
                  onNotify(`Halaman diganti & disimpan ke ${out}`);
                } catch (e) {
                  onNotify(String(e), true);
                } finally {
                  setBusy(false);
                }
              }}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-0.5 text-[11px] disabled:opacity-40"
            >
              Ganti Hal
            </button>
    </div>
          <button
            type="button"
            disabled={busy || toolkit.selected.length === 0}
            onClick={() => {
              setBusy(true);
              tauriApi
                .toolkitDuplicateSelected()
                .then(onUpdate)
                .catch((e) => onNotify(String(e), true))
                .finally(() => setBusy(false));
            }}
            className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
          >
            <CopyPlus className="h-3.5 w-3.5" />
            Duplikat
          </button>
          <button
            type="button"
            disabled={busy || toolkit.selected.length === 0}
            onClick={() => {
              setBusy(true);
              tauriApi
                .toolkitDeleteSelected()
                .then(onUpdate)
                .catch((e) => onNotify(String(e), true))
                .finally(() => setBusy(false));
            }}
            className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--danger-border)] bg-[var(--danger-bg)] px-2.5 py-1 text-xs text-[var(--danger-text)] disabled:opacity-40"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Hapus Terpilih
          </button>
    </div>

        <div className="flex flex-col gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
            GABUNG & EKSTRAK
          </span>
          <button
            type="button"
            disabled={toolkit.pages.length === 0}
            onClick={() => handleExportPdf(false)}
            className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-3 py-1.5 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
          >
            <FileOutput className="h-3.5 w-3.5" />
            Gabung Semua PDF
          </button>
          <button
            type="button"
            disabled={toolkit.selected.length === 0}
            onClick={() => handleExportPdf(true)}
            className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-3 py-1.5 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
          >
            <FileOutput className="h-3.5 w-3.5" />
            Ekstrak Terpilih
          </button>
    </div>

        <div className="flex flex-col gap-1.5 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
          <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
            POTONG PDF (SPLIT)
          </span>
          <div className="flex items-center gap-1.5 text-[11px]">
            <label className="flex items-center gap-1">
              <input
                type="radio"
                name="split-mode"
                checked={splitType === "everyN"}
                onChange={() => setSplitType("everyN")}
              />
              Setiap N
            </label>
            <input
              type="number"
              min={1}
              value={everyN}
              onChange={(e) => setEveryN(Number(e.target.value) || 1)}
              className="w-12 rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-1.5 py-0.5 text-xs"
            />
    </div>
          <div className="flex items-center gap-1.5 text-[11px]">
            <label className="flex items-center gap-1">
              <input
                type="radio"
                name="split-mode"
                checked={splitType === "ranges"}
                onChange={() => setSplitType("ranges")}
              />
              Rentang
            </label>
            <input
              type="text"
              value={splitRanges}
              onChange={(e) => setSplitRanges(e.target.value)}
              className="min-w-0 flex-1 rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-1.5 py-0.5 text-xs"
            />
    </div>
          <label className="flex items-center gap-1 text-[11px]">
            <input
              type="radio"
              name="split-mode"
              checked={splitType === "explode"}
              onChange={() => setSplitType("explode")}
            />
            Pecah Semua (1 hal/file)
          </label>
          <button
            type="button"
            disabled={toolkit.pages.length === 0}
            onClick={handleSplit}
            className="mt-0.5 flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
          >
            <Scissors className="h-3.5 w-3.5" />
            Potong PDF
          </button>
    </div>
      </section>

      {/* Main page grid */}
      <main className="flex-1 overflow-y-auto bg-[var(--bg-canvas)] p-4">
        {toolkit.pages.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
            <img
              src="/bakwan_mascot.png"
              alt="BakwanPDF"
              className="h-24 w-24 object-contain opacity-95"
            />
            <h2 className="text-lg font-semibold text-[var(--accent-amber)]">
              BakwanPDF
            </h2>
            <p className="max-w-sm text-xs text-[var(--text-secondary)]">
              Tarik & lepas file PDF ke sini atau klik Import PDF untuk mulai
              mengatur, memutar, menggabung, memotong, dan mengekstrak teks OCR.
            </p>
            <button
              type="button"
              onClick={handleImportPdf}
              className="mt-1 rounded-md bg-[var(--accent-amber)] px-4 py-2 text-xs font-semibold text-[var(--accent-text)] hover:bg-[var(--accent-amber-hover)]"
            >
              Import PDF
            </button>
    </div>
        ) : (
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
            {toolkit.pages.map((page, index) => {
              const isSelected = selectedSet.has(index);
              const isDragging = dragIdx === index;
              const isDropTarget = dropIdx === index && dragIdx !== index;
              return (
                <div
                  key={page.uid}
                  data-toolkit-card-idx={index}
                  role="button"
                  tabIndex={0}
                  onClick={(e) => {
                    if (e.shiftKey && lastClickedIdx !== null) {
                      const a = Math.min(lastClickedIdx, index) + 1;
                      const b = Math.max(lastClickedIdx, index) + 1;
                      tauriApi
                        .toolkitSelectPreset("range", `${a}-${b}`)
                        .then(onUpdate)
                        .catch((err) => onNotify(String(err), true));
                    } else {
                      setLastClickedIdx(index);
                      if (previewIdx !== null) {
                        setPreviewIdx(index);
                      }
                      tauriApi
                        .toolkitTogglePage(index, e.ctrlKey || e.metaKey)
                        .then(onUpdate)
                        .catch((err) => onNotify(String(err), true));
                    }
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      tauriApi
                        .toolkitTogglePage(index, e.ctrlKey || e.metaKey)
                        .then(onUpdate)
                        .catch((err) => onNotify(String(err), true));
                    }
                  }}
                  className={`group relative flex cursor-pointer flex-col gap-1.5 rounded-lg border p-2 transition-all ${
                    isDropTarget
                      ? "border-[var(--accent-amber)] ring-2 ring-[var(--accent-amber)] bg-[var(--bg-elevated)]"
                      : isDragging
                        ? "scale-[0.98] border-[var(--accent-amber)] opacity-55 bg-[var(--bg-elevated)]"
                        : isSelected
                          ? "border-[var(--accent-amber)] bg-[var(--bg-elevated)]"
                          : "border-[var(--border-passive)] bg-[var(--bg-panel)] hover:border-[var(--border-active)]"
                  }`}
                >
                  <PageThumb page={page} />
                  <div className="flex items-center justify-between gap-1 text-[11px]">
                    <div className="flex items-center gap-1">
                      <span
                        onPointerDown={(e) => startPointerDrag(e, index)}
                        onClick={(e) => e.stopPropagation()}
                        title="Tarik untuk ubah urutan"
                        className="cursor-grab rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--bg-canvas)] hover:text-[var(--accent-amber)] active:cursor-grabbing"
                      >
                        <GripVertical className="h-3.5 w-3.5" />
                      </span>
                      <span className="font-medium text-[var(--text-primary)]">
                        Hal {index + 1}
                      </span>
                    </div>
                    <div className="flex items-center gap-0.5">
                      {page.rotationDeg !== 0 && (
                        <span className="rounded bg-[var(--bg-canvas)] px-1 text-[10px] text-[var(--accent-amber)]">
                          {page.rotationDeg}°
                        </span>
                      )}
                      <button
                        type="button"
                        disabled={index === 0}
                        title="Geser kiri"
                        onClick={(e) => {
                          e.stopPropagation();
                          tauriApi
                            .toolkitReorderPage(index, index - 1)
                            .then(onUpdate)
                            .catch((err) => onNotify(String(err), true));
                        }}
                        className="rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--bg-canvas)] hover:text-[var(--text-primary)] disabled:opacity-30"
                      >
                        <ArrowLeft className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        disabled={index === toolkit.pages.length - 1}
                        title="Geser kanan"
                        onClick={(e) => {
                          e.stopPropagation();
                          tauriApi
                            .toolkitReorderPage(index, index + 1)
                            .then(onUpdate)
                            .catch((err) => onNotify(String(err), true));
                        }}
                        className="rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--bg-canvas)] hover:text-[var(--text-primary)] disabled:opacity-30"
                      >
                        <ArrowRight className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        title="Pratinjau & OCR"
                        onClick={(e) => {
                          e.stopPropagation();
                          setPreviewIdx(index);
                        }}
                        className="rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--bg-canvas)] hover:text-[var(--accent-amber)]"
                      >
                        <Eye className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </main>

      <OcrDrawer
        page={previewPage}
        pageNumber={previewIdx !== null ? previewIdx + 1 : 0}
        allPages={toolkit.pages}
        ocrStatus={ocrStatus}
        defaultLang={ocrLang}
        onSelectPage={setPreviewIdx}
        onClose={() => setPreviewIdx(null)}
        onNotify={onNotify}
      />

      {metaModal && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Informasi Dokumen PDF"
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
        >
          <div className="w-full max-w-md rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs shadow-2xl">
            <h3 className="mb-3 text-sm font-semibold text-[var(--text-primary)]">
              Info Dokumen — {metaModal.name}
            </h3>
            <dl className="grid grid-cols-2 gap-2 text-[var(--text-secondary)]">
              <dt>Jumlah Halaman</dt>
              <dd className="text-[var(--text-primary)]">{metaModal.meta.pageCount}</dd>
              <dt>Judul</dt>
              <dd className="text-[var(--text-primary)]">{metaModal.meta.title ?? "-"}</dd>
              <dt>Penulis</dt>
              <dd className="text-[var(--text-primary)]">{metaModal.meta.author ?? "-"}</dd>
              <dt>Ukuran Halaman</dt>
              <dd className="text-[var(--text-primary)]">
                {metaModal.meta.pageWidthPt.toFixed(0)} × {metaModal.meta.pageHeightPt.toFixed(0)} pt
              </dd>
            </dl>
            <div className="mt-4 flex justify-end">
              <button
                type="button"
                onClick={() => setMetaModal(null)}
                className="rounded-md bg-[var(--accent-amber)] px-3 py-1.5 font-semibold text-[var(--accent-text)]"
              >
                Tutup
              </button>
            </div>
          </div>
        </div>
      )}

      {cropModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-sm rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="mb-2 text-sm font-semibold">Crop Halaman (Margin pt)</h3>
            <div className="mb-3 grid grid-cols-2 gap-2">
              {(["Kiri", "Bawah", "Kanan", "Atas"] as const).map((lbl, idx) => (
                <label key={lbl} className="flex flex-col gap-1">
                  {lbl}
                  <input
                    type="number"
                    value={cropMargins[idx]}
                    onChange={(e) => {
                      const next = [...cropMargins] as [number, number, number, number];
                      next[idx] = Number(e.target.value) || 0;
                      setCropMargins(next);
                    }}
                    className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
                  />
                </label>
              ))}
            </div>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setCropModal(false)} className="rounded border border-[var(--border-passive)] px-3 py-1">Batal</button>
              <button
                type="button"
                disabled={busy}
                onClick={async () => {
                  if (busy) return;
                  const src = resolveTargetSource();
                  if (!src) return;
                  setBusy(true);
                  try {
                    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                    if (!out) return;
                    await tauriApi.toolkitCropPages(src.id, resolveSourcePageIndices(src.id), cropMargins, out);
                    setCropModal(false);
                    onNotify(`Crop disimpan ke ${out}`);
                  } catch (e) {
                    onNotify(String(e), true);
                  } finally {
                    setBusy(false);
                  }
                }}
                className="rounded bg-[var(--accent-amber)] px-3 py-1 font-semibold text-[var(--accent-text)]"
              >
                Simpan Crop
              </button>
            </div>
          </div>
        </div>
      )}

      {resizeModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-sm rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="mb-2 text-sm font-semibold">Ubah Ukuran Halaman (pt)</h3>
            <div className="mb-2 flex gap-1">
              <button type="button" onClick={() => setResizeDims([595.28, 841.89])} className="rounded bg-[var(--bg-elevated)] px-2 py-1">A4</button>
              <button type="button" onClick={() => setResizeDims([612, 792])} className="rounded bg-[var(--bg-elevated)] px-2 py-1">Letter</button>
            </div>
            <div className="mb-3 grid grid-cols-2 gap-2">
              <label className="flex flex-col gap-1">Lebar<input type="number" value={resizeDims[0]} onChange={(e) => setResizeDims([Number(e.target.value) || 595, resizeDims[1]])} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
              <label className="flex flex-col gap-1">Tinggi<input type="number" value={resizeDims[1]} onChange={(e) => setResizeDims([resizeDims[0], Number(e.target.value) || 842])} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" /></label>
            </div>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setResizeModal(false)} className="rounded border border-[var(--border-passive)] px-3 py-1">Batal</button>
              <button
                type="button"
                disabled={busy}
                onClick={async () => {
                  if (busy) return;
                  const src = resolveTargetSource();
                  if (!src) return;
                  setBusy(true);
                  try {
                    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                    if (!out) return;
                    await tauriApi.toolkitResizePages(src.id, resolveSourcePageIndices(src.id), resizeDims[0], resizeDims[1], out);
                    setResizeModal(false);
                    onNotify(`Ukuran disimpan ke ${out}`);
                  } catch (e) {
                    onNotify(String(e), true);
                  } finally {
                    setBusy(false);
                  }
                }}
                className="rounded bg-[var(--accent-amber)] px-3 py-1 font-semibold text-[var(--accent-text)]"
              >
                Simpan Resize
              </button>
            </div>
          </div>
        </div>
      )}
      {dragIdx !== null && (
        <div
          ref={dragBadgeRef}
          className="pointer-events-none fixed top-0 left-0 z-50 rounded-md border border-[var(--accent-amber)] bg-[var(--bg-panel)] px-2.5 py-1 text-xs font-semibold text-[var(--accent-amber)] shadow-lg"
          style={{
            transform: `translate3d(${pointerPosRef.current.x + 12}px, ${pointerPosRef.current.y + 12}px, 0)`,
          }}
        >
          {`Memindahkan Hal ${dragIdx + 1}`}
        </div>
      )}
    </div>
  );
}
