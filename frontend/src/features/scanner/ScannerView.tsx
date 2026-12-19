import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowDown,
  ArrowUp,
  BookOpen,
  Camera,
  CreditCard,
  FileOutput,
  FilePlus2,
  FolderInput,
  ImageDown,
  Layers,
  LayoutGrid,
  Loader2,
  RotateCcw,
  RotateCw,
  ScanLine,
  SlidersHorizontal,
  Sparkles,
  Trash2,
} from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import { ScannerGlCanvas } from "./ScannerGlCanvas";
import { ScannerMultiPreview } from "./ScannerMultiPreview";
import type {
  CustomFilterPreset,
  EnhanceParams,
  EnhancePreset,
  PageSize,
  ScannerProgressEvent,
  ScannerStateDto,
} from "../../types/bakwan";

interface ScannerViewProps {
  scanner: ScannerStateDto;
  customPresets: CustomFilterPreset[];
  onPresetsChange: (next: CustomFilterPreset[]) => void;
  onUpdate: (next: ScannerStateDto) => void;
  onSentToToolkit: (addedPages: number) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

const PRESETS: { id: EnhancePreset; label: string }[] = [
  { id: "Original", label: "Original" },
  { id: "MagicColor", label: "Magic Color" },
  { id: "GrayscaleCrisp", label: "Grayscale" },
  { id: "BwAdaptive", label: "B&W Teks" },
];

export function ScannerView({
  scanner,
  customPresets,
  onPresetsChange,
  onUpdate,
  onSentToToolkit,
  onNotify,
}: ScannerViewProps) {
  const [imageUrl, setImageUrl] = useState<string | null>(null);
  const [rawCompareUrl, setRawCompareUrl] = useState<string | null>(null);
  const [splitCompare, setSplitCompare] = useState(false);
  const [splitRatio, setSplitRatio] = useState(50);
  const [webcamOpen, setWebcamOpen] = useState(false);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const [presetNameInput, setPresetNameInput] = useState("");
  const [customMm, setCustomMm] = useState({ w: 210, h: 297 });
  const customMmRef = useRef(customMm);
  const [draggingCorner, setDraggingCorner] = useState<number | null>(null);
  const [enhanceRevision, setEnhanceRevision] = useState(0);
  const [updatingEnhance, setUpdatingEnhance] = useState(false);
  const [activePresetLoading, setActivePresetLoading] = useState<EnhancePreset | null>(null);
  const [glFallback, setGlFallback] = useState(false);
  const [isDraggingSlider, setIsDraggingSlider] = useState(false);
  const previewImgRef = useRef<HTMLImageElement | null>(null);
  const [selectedBatchIds, setSelectedBatchIds] = useState<Set<number>>(new Set());
  const [isScanning, setIsScanning] = useState(false);
  const [scanProgress, setScanProgress] = useState<ScannerProgressEvent | null>(null);
  const [multiPreview, setMultiPreview] = useState(false);
  const [localBrightness, setLocalBrightness] = useState(0);
  const [localContrast, setLocalContrast] = useState(1);
  const [localSharpness, setLocalSharpness] = useState(0.3);
  const [localJpegQuality, setLocalJpegQuality] = useState(scanner.export.jpeg_quality);
  const enhanceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const exportTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [localCorners, setLocalCorners] = useState<
    [[number, number], [number, number], [number, number], [number, number]] | null
  >(null);
  const localCornersRef = useRef<typeof localCorners>(null);
  const imgContainerRef = useRef<HTMLDivElement | null>(null);

  const selectedPage =
    scanner.selected !== null ? (scanner.pages[scanner.selected] ?? null) : null;

  useEffect(() => {
    const nextCorners = selectedPage ? selectedPage.corners : null;
    localCornersRef.current = nextCorners;
    setLocalCorners(nextCorners);
    if (selectedPage) {
      setLocalBrightness(selectedPage.params.brightness);
      setLocalContrast(selectedPage.params.contrast);
      setLocalSharpness(selectedPage.params.sharpness);
    }
  }, [selectedPage]);

  useEffect(() => {
    setLocalJpegQuality(scanner.export.jpeg_quality);
  }, [scanner.export.jpeg_quality]);

  useEffect(() => {
    const validIds = new Set(scanner.pages.map((p) => p.id));
    setSelectedBatchIds((prev) => {
      if (prev.size === 0) return prev;
      let changed = false;
      const next = new Set<number>();
      for (const id of prev) {
        if (validIds.has(id)) {
          next.add(id);
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [scanner.pages]);

  useEffect(() => {
    let active = true;
    let unlistenFn: (() => void) | null = null;
    try {
      listen<ScannerProgressEvent>("scanner-scan-progress", (event) => {
        if (active) setScanProgress(event.payload);
      })
        .then((fn) => {
          if (active) {
            unlistenFn = fn;
          } else {
            fn();
          }
        })
        .catch(() => {});
    } catch {
      // Ignore outside Tauri runtime
    }
    return () => {
      active = false;
      unlistenFn?.();
    };
  }, []);

  useEffect(() => {
    return () => {
      if (enhanceTimerRef.current) clearTimeout(enhanceTimerRef.current);
      if (exportTimerRef.current) clearTimeout(exportTimerRef.current);
    };
  }, []);

  useEffect(() => {
    if (!selectedPage) {
      setImageUrl(null);
      return;
    }
    let active = true;
    let objectUrl: string | null = null;
    const kind =
      scanner.showEnhanced && selectedPage.scanned ? "preview" : "raw";

    tauriApi
      .scannerGetImageUrl(selectedPage.id, kind)
      .then((url) => {
        if (!active) {
          URL.revokeObjectURL(url);
          return;
        }
        objectUrl = url;
        setImageUrl(url);
      })
      .catch((err) => {
        if (active) onNotify(String(err), true);
      });

    return () => {
      active = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [
    selectedPage?.id,
    selectedPage?.scanned,
    selectedPage?.previewDirty,
    selectedPage?.rotationDeg,
    enhanceRevision,
    scanner.showEnhanced,
    onNotify,
  ]);

  useEffect(() => {
    if (!splitCompare || !selectedPage || !selectedPage.scanned) {
      setRawCompareUrl(null);
      return;
    }
    let active = true;
    let objUrl: string | null = null;
    tauriApi
      .scannerGetImageUrl(selectedPage.id, "raw")
      .then((u) => {
        if (!active) {
          URL.revokeObjectURL(u);
          return;
        }
        objUrl = u;
        setRawCompareUrl(u);
      })
      .catch(() => {});
    return () => {
      active = false;
      if (objUrl) URL.revokeObjectURL(objUrl);
    };
  }, [splitCompare, selectedPage?.id, selectedPage?.scanned]);

  useEffect(() => {
    if (!webcamOpen) {
      streamRef.current?.getTracks().forEach((t) => t.stop());
      streamRef.current = null;
      return;
    }
    if (!navigator.mediaDevices?.getUserMedia) {
      onNotify("Kamera tidak didukung di browser ini", true);
      setWebcamOpen(false);
      return;
    }
    let disposed = false;
    navigator.mediaDevices
      .getUserMedia({ video: { facingMode: "environment" } })
      .then((stream) => {
        if (disposed) {
          stream.getTracks().forEach((t) => t.stop());
          return;
        }
        streamRef.current = stream;
        if (videoRef.current) videoRef.current.srcObject = stream;
      })
      .catch((err) => {
        if (disposed) return;
        onNotify(`Gagal mengakses kamera: ${String(err)}`, true);
        setWebcamOpen(false);
      });
    return () => {
      disposed = true;
      streamRef.current?.getTracks().forEach((t) => t.stop());
      streamRef.current = null;
    };
  }, [webcamOpen, onNotify]);

  const handleCaptureWebcam = () => {
    const vid = videoRef.current;
    if (!vid || vid.videoWidth === 0) return;
    const canvas = document.createElement("canvas");
    canvas.width = vid.videoWidth;
    canvas.height = vid.videoHeight;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.drawImage(vid, 0, 0);
    canvas.toBlob((blob) => {
      if (!blob) return;
      blob.arrayBuffer().then((buf) => {
        tauriApi
          .scannerImportBytes(`cam_${Date.now()}.png`, Array.from(new Uint8Array(buf)))
          .then((next) => {
            onUpdate(next);
            setWebcamOpen(false);
            onNotify("Foto kamera berhasil diimpor");
          })
          .catch((e) => onNotify(String(e), true));
      }).catch((err) => onNotify(`Gagal membaca foto kamera: ${String(err)}`, true));
    }, "image/png");
  };

  const handleImportImages = async () => {
    const picked = await open({
      multiple: true,
      filters: [
        { name: "Images", extensions: ["jpg", "jpeg", "png", "webp"] },
      ],
    });
    if (!picked) return;
    const paths = Array.isArray(picked) ? picked : [picked];
    try {
      const next = await tauriApi.scannerImportImages(paths);
      onUpdate(next);
      onNotify(`Berhasil mengimpor ${paths.length} gambar`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const cornerRafRef = useRef<number | null>(null);
  const [localExtra, setLocalExtra] = useState<
    Partial<Record<"saturation" | "exposure" | "white_balance" | "noise_reduction", number>>
  >({});

  useEffect(() => {
    setLocalExtra({});
    setGlFallback(false);
    setIsDraggingSlider(false);
  }, [selectedPage?.id, selectedPage?.rotationDeg]);

  const handleGlFallback = useCallback(() => {
    setGlFallback(true);
  }, []);

  const liveParams = useMemo<EnhanceParams | null>(() => {
    if (!selectedPage) return null;
    return {
      ...selectedPage.params,
      ...localExtra,
      brightness: localBrightness,
      contrast: localContrast,
      sharpness: localSharpness,
    };
  }, [selectedPage, localExtra, localBrightness, localContrast, localSharpness]);

  const commitEnhanceToBackend = useCallback(
    (override?: Partial<EnhanceParams>) => {
      if (!selectedPage) return;
      if (enhanceTimerRef.current) {
        clearTimeout(enhanceTimerRef.current);
        enhanceTimerRef.current = null;
      }
      const nextParams: EnhanceParams = {
        ...selectedPage.params,
        ...localExtra,
        brightness: localBrightness,
        contrast: localContrast,
        sharpness: localSharpness,
        ...override,
      };
      setUpdatingEnhance(true);
      tauriApi
        .scannerUpdateEnhance(selectedPage.id, nextParams)
        .then((next) => {
          onUpdate(next);
          setLocalExtra({});
          setEnhanceRevision((r) => r + 1);
          setIsDraggingSlider(false);
        })
        .catch((err) => {
          setIsDraggingSlider(false);
          onNotify(String(err), true);
        })
        .finally(() => setUpdatingEnhance(false));
    },
    [selectedPage, localExtra, localBrightness, localContrast, localSharpness, onUpdate, onNotify],
  );

  useEffect(() => {
    return () => {
      if (cornerRafRef.current !== null) {
        cancelAnimationFrame(cornerRafRef.current);
      }
    };
  }, []);

  const handlePointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    const base = localCornersRef.current ?? localCorners;
    if (draggingCorner === null || !base || !imgContainerRef.current) {
      return;
    }
    const rect = imgContainerRef.current.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const nx = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const ny = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
    const next = base.map((pt, idx) =>
      idx === draggingCorner ? ([nx, ny] as [number, number]) : pt,
    ) as [[number, number], [number, number], [number, number], [number, number]];
    localCornersRef.current = next;
    if (cornerRafRef.current === null) {
      cornerRafRef.current = requestAnimationFrame(() => {
        cornerRafRef.current = null;
        if (localCornersRef.current) {
          setLocalCorners(localCornersRef.current);
        }
      });
    }
  };

  const commitCorners = async () => {
    if (cornerRafRef.current !== null) {
      cancelAnimationFrame(cornerRafRef.current);
      cornerRafRef.current = null;
    }
    const latest = localCornersRef.current ?? localCorners;
    if (draggingCorner === null || !selectedPage || !latest) return;
    setLocalCorners(latest);
    setDraggingCorner(null);
    try {
      const next = await tauriApi.scannerSetCorners(
        selectedPage.id,
        latest,
      );
      onUpdate(next);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const exportTargetIds =
    selectedBatchIds.size > 0
      ? scanner.pages.filter((p) => selectedBatchIds.has(p.id)).map((p) => p.id)
      : scanner.pages.map((p) => p.id);

  const exportPageIdsArg =
    selectedBatchIds.size > 0 ? exportTargetIds : undefined;

  const batchScanTargetIds =
    selectedBatchIds.size > 0
      ? scanner.pages
          .filter((p) => selectedBatchIds.has(p.id) && !p.scanned)
          .map((p) => p.id)
      : scanner.pages.filter((p) => !p.scanned).map((p) => p.id);

  const handleExportPdf = async () => {
    const out = await save({
      defaultPath: defaultBakwanFileName("pdf"),
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (!out) return;
    try {
      const msg = await tauriApi.scannerExportPdf(out, exportPageIdsArg);
      onNotify(msg);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleExportImages = async (fmt: "png" | "jpg") => {
    const dir = await open({ directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    try {
      const saved = await tauriApi.scannerExportImages(
        dir,
        fmt,
        exportPageIdsArg,
      );
      onNotify(`Tersimpan ${saved.length} file ${fmt.toUpperCase()}`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const toggleBatchPage = (pageId: number) => {
    setSelectedBatchIds((prev) => {
      const next = new Set(prev);
      if (next.has(pageId)) {
        next.delete(pageId);
      } else {
        next.add(pageId);
      }
      return next;
    });
  };

  const selectAllBatch = () => {
    setSelectedBatchIds(new Set(scanner.pages.map((p) => p.id)));
  };

  const selectUnscannedBatch = () => {
    setSelectedBatchIds(
      new Set(scanner.pages.filter((p) => !p.scanned).map((p) => p.id)),
    );
  };

  const clearBatchSelection = () => {
    setSelectedBatchIds(new Set());
  };

  const handleSingleScan = async () => {
    if (!selectedPage || isScanning) return;
    setIsScanning(true);
    setScanProgress({
      current: 1,
      total: 1,
      pageId: selectedPage.id,
      pageName: selectedPage.name,
      stage: "Memulai scan...",
      percent: 5,
    });
    try {
      const pendingCorners = localCornersRef.current ?? localCorners;
      if (
        pendingCorners &&
        pendingCorners.some(
          (pt, idx) =>
            Math.abs(pt[0] - selectedPage.corners[idx][0]) > 1e-4 ||
            Math.abs(pt[1] - selectedPage.corners[idx][1]) > 1e-4,
        )
      ) {
        await tauriApi.scannerSetCorners(selectedPage.id, pendingCorners);
      }
      const next = await tauriApi.scannerRunScan(selectedPage.id);
      onUpdate(next);
      setEnhanceRevision((v) => v + 1);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setIsScanning(false);
      setScanProgress(null);
    }
  };

  const handleBatchScan = async () => {
    if (isScanning || batchScanTargetIds.length === 0) return;

    setIsScanning(true);
    setScanProgress({
      current: 1,
      total: batchScanTargetIds.length,
      pageId: batchScanTargetIds[0],
      pageName:
        scanner.pages.find((p) => p.id === batchScanTargetIds[0])?.name ??
        "Halaman",
      stage: "Menyiapkan batch scan...",
      percent: 0,
    });
    try {
      const next = await tauriApi.scannerRunBatchScan(batchScanTargetIds);
      onUpdate(next);
      setEnhanceRevision((v) => v + 1);
      onNotify(`Selesai memindai ${batchScanTargetIds.length} halaman`);
    } catch (err) {
      onNotify(String(err), true);
    } finally {
      setIsScanning(false);
      setScanProgress(null);
    }
  };

  const showOverlay =
    selectedPage &&
    localCorners &&
    (!scanner.showEnhanced || !selectedPage.scanned);

  return (
    <div className="flex flex-1 overflow-hidden">
      {/* Left page list */}
      <aside className="flex w-52 shrink-0 flex-col border-r border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
        <div className="mb-3 flex gap-1.5">
          <button
            type="button"
            onClick={handleImportImages}
            className="flex flex-1 items-center justify-center gap-1 rounded-md bg-[var(--accent-amber)] px-2 py-2 text-xs font-semibold text-[var(--accent-text)] hover:bg-[var(--accent-amber-hover)]"
          >
            <FolderInput className="h-3.5 w-3.5" />
            Import
          </button>
          <button
            type="button"
            title="Ambil dari Kamera"
            onClick={() => setWebcamOpen(true)}
            className="flex items-center justify-center rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-2 text-xs text-[var(--text-primary)] hover:border-[var(--border-active)]"
          >
            <Camera className="h-3.5 w-3.5" />
          </button>
        </div>

        {scanner.pages.length > 0 && (
          <div className="mb-2 flex items-center justify-between gap-1 rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1 text-[10px]">
            <span className="text-[var(--text-secondary)]">
              Pilih: {selectedBatchIds.size}/{scanner.pages.length}
            </span>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={selectAllBatch}
                className="rounded px-1.5 py-0.5 text-[var(--text-primary)] hover:bg-[var(--bg-elevated)]"
              >
                Semua
              </button>
              <button
                type="button"
                onClick={selectUnscannedBatch}
                className="rounded px-1.5 py-0.5 text-[var(--text-primary)] hover:bg-[var(--bg-elevated)]"
              >
                Belum
              </button>
              {selectedBatchIds.size > 0 && (
                <button
                  type="button"
                  onClick={clearBatchSelection}
                  className="rounded px-1.5 py-0.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                >
                  Reset
                </button>
              )}
            </div>
          </div>
        )}

        <div className="flex flex-1 flex-col gap-2 overflow-y-auto">
          {scanner.pages.map((p, idx) => (
            <div
              key={p.id}
              onClick={() =>
                tauriApi
                  .scannerSelectPage(idx)
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true))
              }
              className={`flex cursor-pointer items-center justify-between gap-1.5 rounded-md border px-2 py-2 text-xs ${
                scanner.selected === idx
                  ? "border-[var(--accent-amber)] bg-[var(--bg-elevated)]"
                  : "border-[var(--border-passive)] bg-[var(--bg-canvas)] hover:border-[var(--border-active)]"
              }`}
            >
              <input
                type="checkbox"
                checked={selectedBatchIds.has(p.id)}
                aria-label={`Pilih ${p.name} untuk batch scan`}
                onClick={(e) => e.stopPropagation()}
                onChange={() => toggleBatchPage(p.id)}
                className="h-3.5 w-3.5 shrink-0 accent-[var(--accent-amber)]"
              />
              <div className="min-w-0 flex-1">
                <p className="truncate font-medium text-[var(--text-primary)]">
                  {idx + 1}. {p.name}
                </p>
                <p className="text-[10px] text-[var(--text-secondary)]">
                  {p.scanned ? "Sudah di-scan" : "Belum di-scan"}
                </p>
              </div>
              <div className="flex items-center gap-0.5">
                {idx > 0 && (
                  <button
                    type="button"
                    title="Pindah ke atas"
                    onClick={(e) => {
                      e.stopPropagation();
                      tauriApi.scannerReorderPage(idx, idx - 1).then(onUpdate).catch((err) => onNotify(String(err), true));
                    }}
                    className="rounded p-0.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  >
                    <ArrowUp className="h-3 w-3" />
                  </button>
                )}
                {idx < scanner.pages.length - 1 && (
                  <button
                    type="button"
                    title="Pindah ke bawah"
                    onClick={(e) => {
                      e.stopPropagation();
                      tauriApi.scannerReorderPage(idx, idx + 1).then(onUpdate).catch((err) => onNotify(String(err), true));
                    }}
                    className="rounded p-0.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  >
                    <ArrowDown className="h-3 w-3" />
                  </button>
                )}
                <button
                  type="button"
                  title="Hapus halaman"
                  onClick={(e) => {
                    e.stopPropagation();
                    tauriApi
                      .scannerRemovePage(p.id)
                      .then(onUpdate)
                      .catch((err) => onNotify(String(err), true));
                  }}
                  className="rounded p-1 text-[var(--text-secondary)] hover:text-[var(--danger-text)]"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          ))}
        </div>
      </aside>

      {/* Center canvas + toolbar */}
      <section className="flex min-w-0 flex-1 flex-col overflow-hidden bg-[var(--bg-canvas)]">
        <div className="flex min-h-11 shrink-0 flex-wrap items-center justify-between gap-2 border-b border-[var(--border-passive)] bg-[var(--bg-panel)] px-3 py-1.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              disabled={!selectedPage || isScanning}
              onClick={handleSingleScan}
              className="flex shrink-0 whitespace-nowrap items-center gap-1.5 rounded-md bg-[var(--accent-amber)] px-3 py-1 text-xs font-semibold text-[var(--accent-text)] hover:bg-[var(--accent-amber-hover)] disabled:opacity-40"
            >
              {isScanning ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <ScanLine className="h-3.5 w-3.5" />
              )}
              {selectedPage?.scanned ? "Re-Scan" : "Scan"}
            </button>
            <button
              type="button"
              disabled={batchScanTargetIds.length === 0 || isScanning}
              onClick={handleBatchScan}
              className="flex shrink-0 whitespace-nowrap items-center gap-1.5 rounded-md border border-[var(--accent-amber)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs font-semibold text-[var(--accent-amber)] hover:bg-[var(--bg-canvas)] disabled:opacity-40"
              title="Scan halaman yang belum di-scan"
            >
              <Layers className="h-3.5 w-3.5" />
              {`Batch Scan (${batchScanTargetIds.length})`}
            </button>
            <button
              type="button"
              disabled={!selectedPage || isScanning}
              onClick={() =>
                selectedPage &&
                tauriApi
                  .scannerAutoDetectCorners(selectedPage.id)
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true))
              }
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] disabled:opacity-40"
            >
              <Sparkles className="h-3.5 w-3.5" />
              Auto-Detect
            </button>
            <button
              type="button"
              disabled={!selectedPage || isScanning}
              onClick={() =>
                selectedPage &&
                tauriApi
                  .scannerSetCorners(selectedPage.id, [
                    [0.03, 0.03],
                    [0.97, 0.03],
                    [0.97, 0.97],
                    [0.03, 0.97],
                  ])
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true))
              }
              className="shrink-0 whitespace-nowrap rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs text-[var(--text-primary)] disabled:opacity-40"
            >
              Reset Sudut
            </button>
            <button
              type="button"
              disabled={!selectedPage || isScanning}
              onClick={() =>
                selectedPage &&
                tauriApi
                  .scannerRotatePage(selectedPage.id, -90)
                  .then((next) => {
                    onUpdate(next);
                    setEnhanceRevision((v) => v + 1);
                  })
                  .catch((e) => onNotify(String(e), true))
              }
              className="shrink-0 whitespace-nowrap rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] p-1 text-[var(--text-primary)] disabled:opacity-40"
              title="Putar -90°"
            >
              <RotateCcw className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              disabled={!selectedPage || isScanning}
              onClick={() =>
                selectedPage &&
                tauriApi
                  .scannerBookSplit(selectedPage.id)
                  .then((next) => {
                    onUpdate(next);
                    onNotify("Halaman buku dipisah kiri & kanan");
                  })
                  .catch((e) => onNotify(String(e), true))
              }
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1 text-xs text-[var(--text-primary)] disabled:opacity-40"
              title="Mode Buku (Pisah 2 Halaman)"
            >
              <BookOpen className="h-3.5 w-3.5" />
              Buku
            </button>
            <button
              type="button"
              disabled={scanner.pages.length < 2 || isScanning}
              onClick={() => {
                const a = scanner.pages[0];
                const b = scanner.pages[1];
                if (!a || !b) return;
                tauriApi
                  .scannerMergeIdCard(a.id, b.id)
                  .then((next) => {
                    onUpdate(next);
                    onNotify("KTP Depan & Belakang digabung ke A4");
                  })
                  .catch((e) => onNotify(String(e), true));
              }}
              className="flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1 text-xs text-[var(--text-primary)] disabled:opacity-40"
              title="Gabung 2 Halaman Pertama jadi KTP A4"
            >
              <CreditCard className="h-3.5 w-3.5" />
              ID Card
            </button>
            {selectedPage?.scanned && scanner.showEnhanced && (
              <button
                type="button"
                onClick={() => setSplitCompare((v) => !v)}
                className={`flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border px-2 py-1 text-xs ${
                  splitCompare
                    ? "border-[var(--accent-amber)] bg-[var(--accent-amber)] font-semibold text-[var(--accent-text)]"
                    : "border-[var(--border-passive)] bg-[var(--bg-elevated)] text-[var(--text-primary)]"
                }`}
              >
                <SlidersHorizontal className="h-3.5 w-3.5" />
                Before/After
              </button>
            )}
            <button
              type="button"
              disabled={!selectedPage || isScanning}
              onClick={() =>
                selectedPage &&
                tauriApi
                  .scannerRotatePage(selectedPage.id, 90)
                  .then((next) => {
                    onUpdate(next);
                    setEnhanceRevision((v) => v + 1);
                  })
                  .catch((e) => onNotify(String(e), true))
              }
              className="shrink-0 whitespace-nowrap rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] p-1 text-[var(--text-primary)] disabled:opacity-40"
              title="Putar +90°"
            >
              <RotateCw className="h-3.5 w-3.5" />
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              disabled={scanner.pages.length === 0}
              onClick={() => setMultiPreview((v) => !v)}
              className={`flex shrink-0 whitespace-nowrap items-center gap-1 rounded-md border px-2.5 py-1 text-xs font-medium disabled:opacity-40 ${
                multiPreview
                  ? "border-[var(--accent-amber)] bg-[var(--accent-amber)] font-semibold text-[var(--accent-text)]"
                  : "border-[var(--border-passive)] bg-[var(--bg-elevated)] text-[var(--text-primary)] hover:border-[var(--border-active)]"
              }`}
              title="Lihat semua hasil scan dan atur urutan posisi"
            >
              <LayoutGrid className="h-3.5 w-3.5" />
              Multi Preview
            </button>
            {scanner.export.page_size === "A4" && (
              <span className="shrink-0 whitespace-nowrap rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-0.5 text-[11px] text-[var(--accent-amber)]">
                HVS A4
              </span>
            )}
            <div className="flex shrink-0 items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-canvas)] p-0.5 text-xs">
            <button
              type="button"
              onClick={() => {
                setMultiPreview(false);
                tauriApi
                  .scannerSetViewMode(false)
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true));
              }}
              className={`shrink-0 whitespace-nowrap rounded px-2 py-0.5 ${
                !multiPreview && !scanner.showEnhanced
                  ? "bg-[var(--bg-elevated)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)]"
              }`}
            >
              Asli + Sudut
            </button>
            <button
              type="button"
              disabled={!selectedPage?.scanned}
              onClick={() => {
                setMultiPreview(false);
                tauriApi
                  .scannerSetViewMode(true)
                  .then(onUpdate)
                  .catch((e) => onNotify(String(e), true));
              }}
              className={`shrink-0 whitespace-nowrap rounded px-2 py-0.5 disabled:opacity-40 ${
                !multiPreview && scanner.showEnhanced
                  ? "bg-[var(--bg-elevated)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)]"
              }`}
            >
              Hasil Scan
            </button>
          </div>
          </div>
        </div>

        {isScanning && scanProgress && (
          <div className="shrink-0 border-b border-[var(--border-passive)] bg-[var(--bg-elevated)] px-4 py-2">
            <div className="mb-1 flex items-center justify-between text-xs">
              <span className="flex items-center gap-2 font-medium text-[var(--text-primary)]">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-amber)]" />
                Memindai {scanProgress.current}/{scanProgress.total}: {scanProgress.pageName}
              </span>
              <span className="text-[11px] text-[var(--text-secondary)]">
                {scanProgress.stage} · {scanProgress.percent}%
              </span>
            </div>
            <div
              role="progressbar"
              aria-valuenow={scanProgress.percent}
              aria-valuemin={0}
              aria-valuemax={100}
              className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--bg-canvas)]"
            >
              <div
                className="h-full rounded-full bg-[var(--accent-amber)] transition-all duration-200"
                style={{ width: `${scanProgress.percent}%` }}
              />
            </div>
          </div>
        )}

        <div className="flex flex-1 items-center justify-center overflow-auto p-6">
          {multiPreview && scanner.pages.length > 0 ? (
            <ScannerMultiPreview
              pages={scanner.pages}
              selectedIndex={scanner.selected}
              selectedBatchIds={selectedBatchIds}
              enhanceRevision={enhanceRevision}
              disabled={isScanning}
              onToggleBatch={toggleBatchPage}
              onReorder={(fromIdx, toIdx) =>
                tauriApi
                  .scannerReorderPage(fromIdx, toIdx)
                  .then(onUpdate)
                  .catch((err) => onNotify(String(err), true))
              }
              onOpenPage={(idx) => {
                setMultiPreview(false);
                tauriApi
                  .scannerSelectPage(idx)
                  .then(onUpdate)
                  .catch((err) => onNotify(String(err), true));
              }}
              onClose={() => setMultiPreview(false)}
            />
          ) : !selectedPage ? (
            <div className="flex flex-col items-center gap-3 text-center">
              <img
                src="/bakwan_mascot.png"
                alt="BakwanPDF"
                className="h-24 w-24 object-contain"
              />
              <h2 className="text-lg font-semibold text-[var(--accent-amber)]">
                Pemindai Dokumen
              </h2>
              <p className="max-w-sm text-xs text-[var(--text-secondary)]">
                Import foto dokumen (JPG, PNG, WEBP) atau tarik & lepas ke sini.
                Sesuaikan 4 sudut lalu klik Scan.
              </p>
              <button
                type="button"
                onClick={handleImportImages}
                className="rounded-md bg-[var(--accent-amber)] px-4 py-2 text-xs font-semibold text-[var(--accent-text)]"
              >
                Import Gambar
              </button>
            </div>
          ) : (
            <div
              ref={imgContainerRef}
              className="relative inline-flex max-h-full max-w-full items-center justify-center select-none"
            >
              {imageUrl && (
                <div className="relative">
                  <img
                    ref={previewImgRef}
                    src={imageUrl}
                    alt={selectedPage.name}
                    decoding="async"
                    className="max-h-[70vh] max-w-full rounded border border-[var(--border-passive)] object-contain shadow-lg"
                  />
                  {isDraggingSlider &&
                    selectedPage.scanned &&
                    scanner.showEnhanced &&
                    !splitCompare &&
                    !glFallback &&
                    liveParams && (
                      <ScannerGlCanvas
                        sourceImg={previewImgRef.current}
                        baseParams={selectedPage.params}
                        liveParams={liveParams}
                        onFallback={handleGlFallback}
                        className="pointer-events-none absolute inset-0 h-full w-full rounded object-contain"
                      />
                    )}
                  {splitCompare && rawCompareUrl && (
                    <>
                      <img
                        src={rawCompareUrl}
                        alt="Asli"
                        decoding="async"
                        style={{ clipPath: `inset(0 ${100 - splitRatio}% 0 0)` }}
                        className="pointer-events-none absolute inset-0 h-full w-full rounded object-contain"
                      />
                      <input
                        type="range"
                        min={5}
                        max={95}
                        value={splitRatio}
                        aria-label="Perbandingan Before/After"
                        onChange={(e) => setSplitRatio(Number(e.target.value))}
                        className="mt-2 w-full"
                      />
                    </>
                  )}
                </div>
              )}

              {showOverlay && (
                <svg
                  viewBox="0 0 100 100"
                  preserveAspectRatio="none"
                  onPointerMove={handlePointerMove}
                  onPointerUp={(e) => {
                    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
                      e.currentTarget.releasePointerCapture(e.pointerId);
                    }
                    commitCorners();
                  }}
                  className="absolute inset-0 h-full w-full cursor-crosshair"
                >
                  <polygon
                    points={localCorners
                      .map((p) => `${p[0] * 100},${p[1] * 100}`)
                      .join(" ")}
                    fill="rgba(245, 166, 35, 0.14)"
                    stroke="#F5A623"
                    strokeWidth="0.6"
                  />
                  {localCorners.map((p, idx) => (
                    <circle
                      key={idx}
                      cx={p[0] * 100}
                      cy={p[1] * 100}
                      r="1.9"
                      fill="#F5A623"
                      stroke="#141820"
                      strokeWidth="0.5"
                      className="cursor-grab"
                      onPointerDown={(e) => {
                        e.stopPropagation();
                        e.currentTarget.ownerSVGElement?.setPointerCapture(e.pointerId);
                        setDraggingCorner(idx);
                      }}
                    />
                  ))}
                </svg>
              )}
            </div>
          )}
        </div>
      </section>

      {/* Right inspector */}
      <aside className="flex w-68 shrink-0 flex-col gap-4 overflow-y-auto border-l border-[var(--border-passive)] bg-[var(--bg-panel)] p-3.5">
        <div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
              ENHANCEMENT
            </span>
            {updatingEnhance && (
              <span className="flex items-center gap-1 text-[11px] text-[var(--accent-amber)]">
                <Loader2 className="h-3 w-3 animate-spin" />
                Memproses...
              </span>
            )}
          </div>
          <div className="mt-2 grid grid-cols-2 gap-1.5">
            {PRESETS.map((preset) => {
              const active = selectedPage?.params.preset === preset.id;
              const loadingThis = activePresetLoading === preset.id;
              return (
                <button
                  key={preset.id}
                  type="button"
                  disabled={!selectedPage || updatingEnhance}
                  onClick={() => {
                    if (!selectedPage) return;
                    setUpdatingEnhance(true);
                    setActivePresetLoading(preset.id);
                    tauriApi
                      .scannerUpdateEnhance(selectedPage.id, {
                        ...selectedPage.params,
                        preset: preset.id,
                      })
                      .then((next) => {
                        onUpdate(next);
                        setEnhanceRevision((r) => r + 1);
                        onNotify(`Filter ${preset.label} diterapkan`);
                      })
                      .catch((e) => onNotify(String(e), true))
                      .finally(() => {
                        setUpdatingEnhance(false);
                        setActivePresetLoading(null);
                      });
                  }}
                  className={`flex items-center justify-center gap-1 rounded-md border px-2 py-1.5 text-xs font-medium disabled:opacity-40 ${
                    active
                      ? "border-[var(--accent-amber)] bg-[var(--accent-amber)] text-[var(--accent-text)]"
                      : "border-[var(--border-passive)] bg-[var(--bg-elevated)] text-[var(--text-primary)]"
                  }`}
                >
                  {loadingThis && <Loader2 className="h-3 w-3 animate-spin" />}
                  {preset.label}
                </button>
              );
            })}
          </div>
        </div>

        {selectedPage && (
          <div className="flex flex-col gap-2.5 text-xs">
            <label className="flex flex-col gap-1">
              <span className="flex justify-between text-[var(--text-secondary)]">
                <span>Brightness</span>
                <span>{localBrightness.toFixed(2)}</span>
              </span>
              <input
                type="range"
                min={-0.5}
                max={0.5}
                step={0.05}
                value={localBrightness}
                onChange={(e) => {
                  const val = Number(e.target.value);
                  setLocalBrightness(val);
                  setIsDraggingSlider(true);
                  if (glFallback) {
                    if (enhanceTimerRef.current) clearTimeout(enhanceTimerRef.current);
                    enhanceTimerRef.current = setTimeout(
                      () => commitEnhanceToBackend({ brightness: val }),
                      150,
                    );
                  }
                }}
                onPointerUp={() => commitEnhanceToBackend()}
                onKeyUp={() => commitEnhanceToBackend()}
              />
            </label>

            <label className="flex flex-col gap-1">
              <span className="flex justify-between text-[var(--text-secondary)]">
                <span>Contrast</span>
                <span>{localContrast.toFixed(2)}</span>
              </span>
              <input
                type="range"
                min={0.5}
                max={2.0}
                step={0.05}
                value={localContrast}
                onChange={(e) => {
                  const val = Number(e.target.value);
                  setLocalContrast(val);
                  setIsDraggingSlider(true);
                  if (glFallback) {
                    if (enhanceTimerRef.current) clearTimeout(enhanceTimerRef.current);
                    enhanceTimerRef.current = setTimeout(
                      () => commitEnhanceToBackend({ contrast: val }),
                      150,
                    );
                  }
                }}
                onPointerUp={() => commitEnhanceToBackend()}
                onKeyUp={() => commitEnhanceToBackend()}
              />
            </label>

            <label className="flex flex-col gap-1">
              <span className="flex justify-between text-[var(--text-secondary)]">
                <span>Sharpness</span>
                <span>{localSharpness.toFixed(2)}</span>
              </span>
              <input
                type="range"
                min={0.0}
                max={1.0}
                step={0.05}
                value={localSharpness}
                onChange={(e) => {
                  const val = Number(e.target.value);
                  setLocalSharpness(val);
                  setIsDraggingSlider(true);
                  if (glFallback) {
                    if (enhanceTimerRef.current) clearTimeout(enhanceTimerRef.current);
                    enhanceTimerRef.current = setTimeout(
                      () => commitEnhanceToBackend({ sharpness: val }),
                      150,
                    );
                  }
                }}
                onPointerUp={() => commitEnhanceToBackend()}
                onKeyUp={() => commitEnhanceToBackend()}
              />
            </label>

            <div className="grid grid-cols-2 gap-1.5 pt-1">
              {(
                [
                  ["auto_enhance", "Auto Enhance"],
                  ["document_filter", "Doc Filter"],
                  ["shadow_removal", "Hapus Bayangan"],
                  ["background_removal", "Hapus Latar"],
                ] as const
              ).map(([key, label]) => (
                <label key={key} className="flex items-center gap-1 text-[11px]">
                  <input
                    type="checkbox"
                    checked={Boolean(selectedPage.params[key])}
                    disabled={updatingEnhance}
                    onChange={(e) => {
                      const nextParams: EnhanceParams = {
                        ...selectedPage.params,
                        [key]: e.target.checked,
                      };
                      setUpdatingEnhance(true);
                      tauriApi
                        .scannerUpdateEnhance(selectedPage.id, nextParams)
                        .then((next) => {
                          onUpdate(next);
                          setEnhanceRevision((r) => r + 1);
                        })
                        .catch((err) => onNotify(String(err), true))
                        .finally(() => setUpdatingEnhance(false));
                    }}
                  />
                  {label}
                </label>
              ))}
            </div>

            {(
              [
                ["saturation", "Saturasi", -0.8, 0.8, 0.1],
                ["exposure", "Exposure", -0.8, 0.8, 0.1],
                ["white_balance", "White Balance", -0.8, 0.8, 0.1],
                ["noise_reduction", "Denoise", 0, 1, 0.1],
              ] as const
            ).map(([key, label, min, max, step]) => {
              const displayVal = Number(localExtra[key] ?? selectedPage.params[key] ?? 0);
              return (
              <label key={key} className="flex flex-col gap-0.5">
                <span className="flex justify-between text-[var(--text-secondary)]">
                  <span>{label}</span>
                  <span>{displayVal.toFixed(1)}</span>
                </span>
                <input
                  type="range"
                  min={min}
                  max={max}
                  step={step}
                  value={displayVal}
                  onChange={(e) => {
                    const val = Number(e.target.value);
                    setLocalExtra((prev) => ({ ...prev, [key]: val }));
                    setIsDraggingSlider(true);
                    if (glFallback) {
                      if (enhanceTimerRef.current) clearTimeout(enhanceTimerRef.current);
                      enhanceTimerRef.current = setTimeout(
                        () => commitEnhanceToBackend({ [key]: val }),
                        120,
                      );
                    }
                  }}
                  onPointerUp={() => commitEnhanceToBackend()}
                  onKeyUp={() => commitEnhanceToBackend()}
                />
              </label>
              );
            })}

            <button
              type="button"
              disabled={updatingEnhance}
              onClick={() => {
                setUpdatingEnhance(true);
                tauriApi
                  .scannerResetEnhance(selectedPage.id)
                  .then((next) => {
                    onUpdate(next);
                    setEnhanceRevision((r) => r + 1);
                    setIsDraggingSlider(false);
                    onNotify("Pengaturan filter direset");
                  })
                  .catch((err) => onNotify(String(err), true))
                  .finally(() => setUpdatingEnhance(false));
              }}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] py-1 text-[11px] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              Reset Pengaturan Gambar
            </button>

            <div className="border-t border-[var(--border-passive)] pt-2">
              <div className="flex gap-1">
                <input
                  value={presetNameInput}
                  onChange={(e) => setPresetNameInput(e.target.value)}
                  placeholder="Nama preset..."
                  className="min-w-0 flex-1 rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-1.5 py-1 text-[11px]"
                />
                <button
                  type="button"
                  onClick={() => {
                    if (!presetNameInput.trim()) return;
                    tauriApi
                      .presetsSave(presetNameInput.trim(), selectedPage.params)
                      .then((next) => {
                        onPresetsChange(next);
                        setPresetNameInput("");
                        onNotify("Preset disimpan");
                      })
                      .catch((err) => onNotify(String(err), true));
                  }}
                  className="rounded bg-[var(--bg-elevated)] px-2 py-1 text-[11px]"
                >
                  Simpan
                </button>
              </div>
              {customPresets.length > 0 && (
                <div className="mt-1.5 flex flex-wrap gap-1">
                  {customPresets.map((cp) => (
                    <span key={cp.id} className="inline-flex items-center gap-1 rounded bg-[var(--bg-canvas)] px-1.5 py-0.5 text-[10px]">
                      <button
                        type="button"
                        onClick={() =>
                          tauriApi
                            .scannerUpdateEnhance(selectedPage.id, cp.params)
                            .then((next) => {
                              onUpdate(next);
                              setEnhanceRevision((r) => r + 1);
                            })
                            .catch((err) => onNotify(String(err), true))
                        }
                      >
                        {cp.name}
                      </button>
                      <button
                        type="button"
                        onClick={() => tauriApi.presetsDelete(cp.id).then(onPresetsChange).catch(() => {})}
                        className="text-[var(--danger-text)]"
                      >
                        ×
                      </button>
                    </span>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        <div className="border-t border-[var(--border-passive)] pt-3">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-semibold tracking-wider text-[var(--text-secondary)]">
              EKSPOR
            </span>
            {scanner.pages.length > 0 && (
              <span className="text-[10px] text-[var(--accent-amber)]">
                {selectedBatchIds.size > 0
                  ? `${exportTargetIds.length} dipilih`
                  : `Semua (${exportTargetIds.length})`}
              </span>
            )}
          </div>
          <div className="mt-2 flex flex-col gap-2 text-xs">
            <select
              value={typeof scanner.export.page_size === "string" ? scanner.export.page_size : "Custom"}
              onChange={(e) => {
                const v = e.target.value;
                const ps: PageSize =
                  v === "Custom"
                    ? { Custom: { width_mm: customMm.w, height_mm: customMm.h } }
                    : (v as PageSize);
                  tauriApi
                  .scannerSetExportConfig({
                    ...scanner.export,
                    page_size: ps,
                  })
                  .then((next) => {
                    onUpdate(next);
                    setEnhanceRevision((r) => r + 1);
                  })
                  .catch((err) => onNotify(String(err), true));
              }}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1.5 text-[var(--text-primary)]"
            >
              <option value="A4">HVS A4 (210 × 297 mm)</option>
              <option value="Letter">Ukuran Letter</option>
              <option value="FitToImage">Sesuai Gambar</option>
              <option value="Custom">Kustom (mm)</option>
            </select>
            {typeof scanner.export.page_size !== "string" && (
              <div className="grid grid-cols-2 gap-1.5">
                <input
                  type="number"
                  value={customMm.w}
                  onChange={(e) => {
                    const w = Number(e.target.value) || 210;
                    const nextMm = { ...customMmRef.current, w };
                    customMmRef.current = nextMm;
                    setCustomMm(nextMm);
                    tauriApi
                      .scannerSetExportConfig({
                        ...scanner.export,
                        page_size: { Custom: { width_mm: w, height_mm: nextMm.h } },
                      })
                      .then(onUpdate)
                      .catch(() => {});
                  }}
                  className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-1.5 py-1"
                  placeholder="W mm"
                />
                <input
                  type="number"
                  value={customMm.h}
                  onChange={(e) => {
                    const h = Number(e.target.value) || 297;
                    const nextMm = { ...customMmRef.current, h };
                    customMmRef.current = nextMm;
                    setCustomMm(nextMm);
                    tauriApi
                      .scannerSetExportConfig({
                        ...scanner.export,
                        page_size: { Custom: { width_mm: nextMm.w, height_mm: h } },
                      })
                      .then(onUpdate)
                      .catch(() => {});
                  }}
                  className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-1.5 py-1"
                  placeholder="H mm"
                />
              </div>
            )}

            <label className="flex flex-col gap-1">
              <span className="flex justify-between text-[var(--text-secondary)]">
                <span>Kualitas JPEG</span>
                <span>{localJpegQuality}%</span>
              </span>
              <input
                type="range"
                min={40}
                max={100}
                step={5}
                value={localJpegQuality}
                onChange={(e) => {
                  const val = Number(e.target.value);
                  setLocalJpegQuality(val);
                  if (exportTimerRef.current) clearTimeout(exportTimerRef.current);
                  const nextCfg = { ...scanner.export, jpeg_quality: val };
                  exportTimerRef.current = setTimeout(() => {
                    tauriApi
                      .scannerSetExportConfig(nextCfg)
                      .then(onUpdate)
                      .catch((err) => onNotify(String(err), true));
                  }, 150);
                }}
              />
            </label>

            <button
              type="button"
              disabled={scanner.pages.length === 0}
              onClick={handleExportPdf}
              className="flex items-center justify-center gap-1.5 rounded-md bg-[var(--accent-amber)] px-3 py-2 font-semibold text-[var(--accent-text)] hover:bg-[var(--accent-amber-hover)] disabled:opacity-40"
            >
              <FileOutput className="h-3.5 w-3.5" />
              Ekspor PDF
            </button>

            <div className="grid grid-cols-2 gap-1.5">
              <button
                type="button"
                disabled={scanner.pages.length === 0}
                onClick={() => handleExportImages("png")}
                className="flex items-center justify-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] py-1.5 text-[var(--text-primary)] disabled:opacity-40"
              >
                <ImageDown className="h-3.5 w-3.5" />
                PNG
              </button>
              <button
                type="button"
                disabled={scanner.pages.length === 0}
                onClick={() => handleExportImages("jpg")}
                className="flex items-center justify-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] py-1.5 text-[var(--text-primary)] disabled:opacity-40"
              >
                <ImageDown className="h-3.5 w-3.5" />
                JPG
              </button>
            </div>

            <button
              type="button"
              disabled={scanner.pages.length === 0}
              onClick={() =>
                tauriApi
                  .scannerSendToToolkit(exportPageIdsArg)
                  .then((count) => onSentToToolkit(count))
                  .catch((err) => onNotify(String(err), true))
              }
              className="flex items-center justify-center gap-1.5 rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-3 py-1.5 text-[var(--text-primary)] hover:border-[var(--border-active)] disabled:opacity-40"
            >
              <FilePlus2 className="h-3.5 w-3.5" />
              Sisipkan ke PDF Toolkit
            </button>
          </div>
        </div>
      </aside>

      {webcamOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
          <div className="flex w-full max-w-lg flex-col gap-3 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="text-sm font-semibold">Ambil Dokumen via Kamera</h3>
            <video ref={videoRef} autoPlay playsInline className="max-h-80 w-full rounded bg-black object-contain" />
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setWebcamOpen(false)} className="rounded border border-[var(--border-passive)] px-3 py-1.5">
                Batal
              </button>
              <button type="button" onClick={handleCaptureWebcam} className="rounded bg-[var(--accent-amber)] px-4 py-1.5 font-semibold text-[var(--accent-text)]">
                Ambil Foto
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
