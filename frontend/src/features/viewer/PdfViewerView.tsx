import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  FileSearch,
  FolderInput,
  Info,
  Maximize2,
  Printer,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { isTauriRuntime, tauriApi } from "../../services/tauriApi";
import { useActivePdfSource } from "../../hooks/useActivePdfSource";
import type {
  PdfMetadataDto,
  ToolkitStateDto,
  ViewerSearchMatch,
} from "../../types/bakwan";

interface PdfViewerViewProps {
  toolkit: ToolkitStateDto;
  onImportPdf: (paths: string[]) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

interface ProgressivePageProps {
  sourceId: number;
  pageIndex: number;
  hiDim: number;
  alt: string;
  className?: string;
  style?: React.CSSProperties;
  onNotify?: (msg: string, isError?: boolean) => void;
}

function ProgressivePdfPage({
  sourceId,
  pageIndex,
  hiDim,
  alt,
  className,
  style,
  onNotify,
}: ProgressivePageProps) {
  const inTauri = isTauriRuntime();
  const [lowSrc, setLowSrc] = useState<string | null>(() =>
    inTauri ? tauriApi.pdfPageProtocolUrl(sourceId, pageIndex, 240, "normal") : null,
  );
  const [hiSrc, setHiSrc] = useState<string | null>(() =>
    inTauri ? tauriApi.pdfPageProtocolUrl(sourceId, pageIndex, hiDim, "high") : null,
  );
  const [hiReady, setHiReady] = useState(false);

  useEffect(() => {
    setHiReady(false);
    if (inTauri) {
      setLowSrc(tauriApi.pdfPageProtocolUrl(sourceId, pageIndex, 240, "normal"));
      setHiSrc(tauriApi.pdfPageProtocolUrl(sourceId, pageIndex, hiDim, "high"));
      return;
    }

    let active = true;
    const urls: string[] = [];
    tauriApi
      .toolkitRenderPageUrl(sourceId, pageIndex, 240)
      .then((url) => {
        if (!active) {
          URL.revokeObjectURL(url);
          return;
        }
        urls.push(url);
        setLowSrc(url);
      })
      .catch(() => {});

    tauriApi
      .toolkitRenderPageUrl(sourceId, pageIndex, hiDim)
      .then((url) => {
        if (!active) {
          URL.revokeObjectURL(url);
          return;
        }
        urls.push(url);
        setHiSrc(url);
      })
      .catch((e) => onNotify?.(String(e), true));

    return () => {
      active = false;
      for (const u of urls) URL.revokeObjectURL(u);
    };
  }, [inTauri, sourceId, pageIndex, hiDim, onNotify]);

  return (
    <div className="relative inline-block overflow-hidden rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] shadow-xl" style={style}>
      {lowSrc && (
        <img
          key={`low-${sourceId}-${pageIndex}`}
          src={lowSrc}
          alt={alt}
          decoding="async"
          className={`${className ?? "block h-full w-full object-contain"} transition-opacity duration-150`}
          style={{ filter: hiReady ? undefined : "blur(0.5px)" }}
        />
      )}
      {hiSrc && (
        <img
          key={`hi-${sourceId}-${pageIndex}-${hiDim}`}
          src={hiSrc}
          alt={alt}
          decoding="async"
          onLoad={() => setHiReady(true)}
          className={`absolute inset-0 h-full w-full object-contain transition-opacity duration-150 ${
            hiReady ? "opacity-100" : "opacity-0"
          }`}
        />
      )}
    </div>
  );
}

interface TileOverlayState {
  url: string;
  leftPct: number;
  topPct: number;
  widthPct: number;
  heightPct: number;
}

export function PdfViewerView({
  toolkit,
  onImportPdf,
  onNotify,
}: PdfViewerViewProps) {
  const [pageIdx, setPageIdx] = useState(0);
  const [zoom, setZoom] = useState(1.0);
  const [layout, setLayout] = useState<"single" | "two" | "continuous">("single");
  const [fitMode, setFitMode] = useState<"width" | "page">("page");
  const [pageText, setPageText] = useState("");
  const [showTextPanel, setShowTextPanel] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [matches, setMatches] = useState<ViewerSearchMatch[]>([]);
  const [metaModal, setMetaModal] = useState<PdfMetadataDto | null>(null);
  const [pageAspect, setPageAspect] = useState(595.28 / 841.89);
  const [scrollState, setScrollState] = useState({ top: 0, height: 640 });
  const [tileOverlay, setTileOverlay] = useState<TileOverlayState | null>(null);

  const mainRef = useRef<HTMLElement | null>(null);
  const pageBoxRef = useRef<HTMLDivElement | null>(null);
  const prevPageRef = useRef(0);
  const scrollRafRef = useRef<number | null>(null);
  const tileRafRef = useRef<number | null>(null);

  const { setSelectedSourceId, activeSource } = useActivePdfSource(toolkit.sources);
  const totalPages = activeSource?.pageCount ?? 0;

  useEffect(() => {
    setPageIdx(0);
    prevPageRef.current = 0;
    setMatches([]);
    setTileOverlay(null);
    if (!activeSource) return;
    let active = true;
    tauriApi
      .toolkitGetMetadata(activeSource.id)
      .then((meta) => {
        if (active && meta.pageWidthPt > 0 && meta.pageHeightPt > 0) {
          setPageAspect(meta.pageWidthPt / meta.pageHeightPt);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [activeSource?.id]);

  // Cancel stale renders, extract text, and schedule predictive lookahead prefetch.
  useEffect(() => {
    if (!activeSource) return;
    let active = true;
    const dir = pageIdx >= prevPageRef.current ? 1 : -1;
    prevPageRef.current = pageIdx;

    if (isTauriRuntime()) {
      tauriApi.toolkitCancelRenders("viewer-prefetch").catch(() => {});
      tauriApi.toolkitCancelRenders("viewer-tile").catch(() => {});
      const prefetchTargets = [pageIdx + dir, pageIdx + dir * 2, pageIdx - dir].filter(
        (idx) => idx >= 0 && idx < totalPages && idx !== pageIdx,
      );
      if (prefetchTargets.length > 0) {
        tauriApi
          .toolkitPrefetchPages(activeSource.id, prefetchTargets, 1400)
          .catch(() => {});
      }
    }

    tauriApi
      .viewerGetPageText(activeSource.id, pageIdx)
      .then((txt) => {
        if (active) setPageText(txt);
      })
      .catch(() => {});

    return () => {
      active = false;
    };
  }, [activeSource, pageIdx, totalPages]);

  const updateViewportTile = useCallback(() => {
    if (
      !activeSource ||
      layout !== "single" ||
      zoom <= 1.5 ||
      !isTauriRuntime() ||
      !mainRef.current ||
      !pageBoxRef.current
    ) {
      setTileOverlay(null);
      return;
    }

    const containerRect = mainRef.current.getBoundingClientRect();
    const pageRect = pageBoxRef.current.getBoundingClientRect();
    if (pageRect.width <= 0 || pageRect.height <= 0) return;

    const visLeft = Math.max(containerRect.left, pageRect.left);
    const visTop = Math.max(containerRect.top, pageRect.top);
    const visRight = Math.min(containerRect.right, pageRect.right);
    const visBottom = Math.min(containerRect.bottom, pageRect.bottom);
    if (visRight <= visLeft || visBottom <= visTop) {
      setTileOverlay(null);
      return;
    }

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const fullW = Math.min(7200, Math.round(pageRect.width * dpr));
    const fullH = Math.min(10000, Math.round(pageRect.height * dpr));
    const leftRatio = (visLeft - pageRect.left) / pageRect.width;
    const topRatio = (visTop - pageRect.top) / pageRect.height;
    const widthRatio = (visRight - visLeft) / pageRect.width;
    const heightRatio = (visBottom - visTop) / pageRect.height;

    const tileX = Math.max(0, Math.floor(leftRatio * fullW));
    const tileY = Math.max(0, Math.floor(topRatio * fullH));
    const tileW = Math.min(2048, Math.max(32, Math.ceil(widthRatio * fullW)));
    const tileH = Math.min(2048, Math.max(32, Math.ceil(heightRatio * fullH)));

    setTileOverlay({
      url: tauriApi.pdfTileProtocolUrl(
        activeSource.id,
        pageIdx,
        fullW,
        fullH,
        tileX,
        tileY,
        tileW,
        tileH,
      ),
      leftPct: leftRatio * 100,
      topPct: topRatio * 100,
      widthPct: widthRatio * 100,
      heightPct: heightRatio * 100,
    });
  }, [activeSource, layout, pageIdx, zoom]);

  useEffect(() => {
    const id = requestAnimationFrame(() => updateViewportTile());
    return () => cancelAnimationFrame(id);
  }, [updateViewportTile]);

  useEffect(() => {
    return () => {
      if (scrollRafRef.current !== null) cancelAnimationFrame(scrollRafRef.current);
      if (tileRafRef.current !== null) cancelAnimationFrame(tileRafRef.current);
    };
  }, []);

  const slotWidth = Math.round(560 * zoom);
  const slotPageHeight = Math.round(slotWidth / Math.max(0.25, pageAspect));
  const slotHeight = slotPageHeight + 16;

  const virtualRange = useMemo(() => {
    if (layout !== "continuous" || totalPages === 0) {
      return { start: 0, end: -1 };
    }
    const start = Math.max(0, Math.floor(scrollState.top / slotHeight) - 1);
    const end = Math.min(
      totalPages - 1,
      Math.ceil((scrollState.top + scrollState.height) / slotHeight) + 1,
    );
    return { start, end };
  }, [layout, scrollState.height, scrollState.top, slotHeight, totalPages]);

  const jumpToPage = (idx: number) => {
    const clamped = Math.max(0, Math.min(totalPages - 1, idx));
    setPageIdx(clamped);
    if (layout === "continuous" && mainRef.current) {
      mainRef.current.scrollTo({ top: clamped * slotHeight, behavior: "auto" });
    }
  };

  const handleMainScroll = () => {
    if (layout === "continuous" && mainRef.current && scrollRafRef.current === null) {
      scrollRafRef.current = requestAnimationFrame(() => {
        scrollRafRef.current = null;
        const el = mainRef.current;
        if (!el) return;
        setScrollState({ top: el.scrollTop, height: el.clientHeight });
        const centered = Math.max(
          0,
          Math.min(
            totalPages - 1,
            Math.floor((el.scrollTop + el.clientHeight * 0.35) / slotHeight),
          ),
        );
        setPageIdx((prev) => (prev === centered ? prev : centered));
      });
    } else if (layout === "single" && zoom > 1.5 && tileRafRef.current === null) {
      tileRafRef.current = requestAnimationFrame(() => {
        tileRafRef.current = null;
        updateViewportTile();
      });
    }
  };

  const handleOpen = async () => {
    const picked = await open({
      multiple: false,
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (!picked) return;
    onImportPdf(Array.isArray(picked) ? picked : [picked]);
  };

  const handleSearch = async () => {
    if (!activeSource || !searchQuery.trim()) return;
    try {
      const res = await tauriApi.viewerSearchText(activeSource.id, searchQuery);
      setMatches(res);
      if (res.length > 0) jumpToPage(res[0].pageIndex);
      onNotify(`Ditemukan ${res.length} halaman cocok`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleFullscreen = () => {
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else {
      document.documentElement.requestFullscreen().catch(() => {});
    }
  };

  if (!activeSource) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-3 bg-[var(--bg-canvas)] p-6 text-xs text-[var(--text-secondary)]">
        <p>Belum ada PDF yang dibuka di Viewer.</p>
        <button
          type="button"
          onClick={handleOpen}
          className="flex items-center gap-1.5 rounded-md bg-[var(--accent-amber)] px-4 py-2 font-semibold text-[var(--accent-text)]"
        >
          <FolderInput className="h-4 w-4" />
          Buka PDF
        </button>
      </div>
    );
  }

  const singleWidth =
    fitMode === "width" ? `${Math.round(zoom * 100)}%` : `${Math.round(560 * zoom)}px`;
  const hiDim = zoom > 1.5 ? 1600 : 1400;

  return (
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg-canvas)]">
      <div className="flex flex-wrap items-center gap-2 border-b border-[var(--border-passive)] bg-[var(--bg-panel)] px-3 py-2 text-xs">
        <button
          type="button"
          disabled={pageIdx <= 0}
          onClick={() => jumpToPage(pageIdx - 1)}
          className="rounded border border-[var(--border-passive)] p-1 disabled:opacity-40"
        >
          <ChevronLeft className="h-4 w-4" />
        </button>
        <span>
          Hal {pageIdx + 1} / {totalPages}
        </span>
        <button
          type="button"
          disabled={pageIdx >= totalPages - 1}
          onClick={() => jumpToPage(pageIdx + 1)}
          className="rounded border border-[var(--border-passive)] p-1 disabled:opacity-40"
        >
          <ChevronRight className="h-4 w-4" />
        </button>

        {toolkit.sources.length > 1 && (
          <select
            aria-label="Pilih Dokumen PDF"
            value={activeSource.id}
            onChange={(e) => setSelectedSourceId(Number(e.target.value))}
            className="max-w-44 truncate rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1 text-xs"
          >
            {toolkit.sources.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        )}

        <div className="mx-1 h-4 w-px bg-[var(--border-passive)]" />

        <button
          type="button"
          onClick={() => setZoom((z) => Math.max(0.4, +(z - 0.15).toFixed(2)))}
          className="rounded border border-[var(--border-passive)] p-1"
        >
          <ZoomOut className="h-3.5 w-3.5" />
        </button>
        <span>{Math.round(zoom * 100)}%</span>
        <button
          type="button"
          onClick={() => setZoom((z) => Math.min(3.5, +(z + 0.15).toFixed(2)))}
          className="rounded border border-[var(--border-passive)] p-1"
        >
          <ZoomIn className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => setFitMode(fitMode === "page" ? "width" : "page")}
          className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1"
        >
          {fitMode === "page" ? "Fit Page" : "Fit Width"}
        </button>

        <select
          value={layout}
          onChange={(e) => setLayout(e.target.value as "single" | "two" | "continuous")}
          className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
        >
          <option value="single">1 Halaman</option>
          <option value="two">2 Halaman</option>
          <option value="continuous">Scroll</option>
        </select>

        <div className="ml-auto flex items-center gap-1.5">
          <input
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") handleSearch();
            }}
            placeholder="Cari teks..."
            className="w-36 rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
          />
          <button
            type="button"
            onClick={handleSearch}
            className="rounded border border-[var(--border-passive)] p-1.5"
          >
            <FileSearch className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => setShowTextPanel((v) => !v)}
            className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1"
          >
            Teks
          </button>
          <button
            type="button"
            onClick={() =>
              tauriApi
                .toolkitGetMetadata(activeSource.id)
                .then(setMetaModal)
                .catch((e) => onNotify(String(e), true))
            }
            className="rounded border border-[var(--border-passive)] p-1.5"
          >
            <Info className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => window.print()}
            className="rounded border border-[var(--border-passive)] p-1.5"
          >
            <Printer className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={handleFullscreen}
            className="rounded border border-[var(--border-passive)] p-1.5"
          >
            <Maximize2 className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div className="flex flex-1 overflow-hidden">
        <aside className="flex w-36 shrink-0 flex-col gap-1 overflow-y-auto border-r border-[var(--border-passive)] bg-[var(--bg-panel)] p-2 text-xs">
          {Array.from({ length: totalPages }, (_, idx) => (
            <button
              key={idx}
              type="button"
              onClick={() => jumpToPage(idx)}
              className={`rounded px-2 py-1.5 text-left ${
                pageIdx === idx
                  ? "bg-[var(--accent-amber)] font-semibold text-[var(--accent-text)]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)]"
              }`}
            >
              Halaman {idx + 1}
            </button>
          ))}
        </aside>

        <main
          ref={mainRef}
          onScroll={handleMainScroll}
          className="flex flex-1 items-start justify-center gap-4 overflow-auto p-6"
        >
          {layout === "continuous" ? (
            <div className="flex w-full flex-col items-center">
              <div style={{ height: virtualRange.start * slotHeight }} />
              {Array.from(
                { length: Math.max(0, virtualRange.end - virtualRange.start + 1) },
                (_, offset) => {
                  const idx = virtualRange.start + offset;
                  return (
                    <div
                      key={idx}
                      style={{ height: slotHeight }}
                      className="flex items-start justify-center pb-4"
                    >
                      <ProgressivePdfPage
                        sourceId={activeSource.id}
                        pageIndex={idx}
                        hiDim={1200}
                        alt={`Halaman ${idx + 1}`}
                        style={{
                          width: `${slotWidth}px`,
                          height: `${slotPageHeight}px`,
                        }}
                      />
                    </div>
                  );
                },
              )}
              <div
                style={{
                  height: Math.max(0, (totalPages - 1 - virtualRange.end) * slotHeight),
                }}
              />
            </div>
          ) : (
            <>
              <div ref={pageBoxRef} className="relative inline-block">
                <ProgressivePdfPage
                  sourceId={activeSource.id}
                  pageIndex={pageIdx}
                  hiDim={hiDim}
                  alt={`Halaman ${pageIdx + 1}`}
                  style={{
                    width: singleWidth,
                    aspectRatio: `${pageAspect}`,
                    maxHeight: fitMode === "page" && zoom <= 1 ? "82vh" : undefined,
                  }}
                  onNotify={onNotify}
                />
                {tileOverlay && zoom > 1.5 && (
                  <img
                    src={tileOverlay.url}
                    alt=""
                    decoding="async"
                    style={{
                      left: `${tileOverlay.leftPct}%`,
                      top: `${tileOverlay.topPct}%`,
                      width: `${tileOverlay.widthPct}%`,
                      height: `${tileOverlay.heightPct}%`,
                    }}
                    className="pointer-events-none absolute rounded-none object-fill"
                  />
                )}
              </div>
              {layout === "two" && pageIdx + 1 < totalPages && (
                <ProgressivePdfPage
                  sourceId={activeSource.id}
                  pageIndex={pageIdx + 1}
                  hiDim={1200}
                  alt={`Halaman ${pageIdx + 2}`}
                  style={{
                    width: `${Math.round(460 * zoom)}px`,
                    aspectRatio: `${pageAspect}`,
                    maxHeight: "82vh",
                  }}
                />
              )}
            </>
          )}
        </main>

        {(showTextPanel || matches.length > 0) && (
          <aside className="flex w-72 shrink-0 flex-col gap-2 border-l border-[var(--border-passive)] bg-[var(--bg-panel)] p-3 text-xs">
            {matches.length > 0 && (
              <div className="max-h-36 overflow-y-auto border-b border-[var(--border-passive)] pb-2">
                <p className="mb-1 font-semibold text-[var(--accent-amber)]">
                  Hasil Pencarian
                </p>
                {matches.map((m) => (
                  <button
                    key={m.pageIndex}
                    type="button"
                    onClick={() => jumpToPage(m.pageIndex)}
                    className="mb-1 block w-full rounded bg-[var(--bg-canvas)] p-1.5 text-left hover:border hover:border-[var(--accent-amber)]"
                  >
                    <span className="font-semibold">Hal {m.pageIndex + 1}:</span>{" "}
                    {m.snippet}
                  </button>
                ))}
              </div>
            )}
            <div className="flex items-center justify-between">
              <span className="font-semibold">Teks Halaman {pageIdx + 1}</span>
              <button
                type="button"
                onClick={() => {
                  navigator.clipboard
                    .writeText(pageText)
                    .then(() => onNotify("Teks disalin"))
                    .catch(() => {});
                }}
                className="flex items-center gap-1 rounded border border-[var(--border-passive)] px-2 py-0.5"
              >
                <Copy className="h-3 w-3" />
                Salin
              </button>
            </div>
            <textarea
              readOnly
              value={pageText}
              className="flex-1 resize-none rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] p-2 font-mono text-[11px]"
            />
          </aside>
        )}
      </div>

      {metaModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-sm rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="mb-2 text-sm font-semibold">Info Dokumen</h3>
            <p>Halaman: {metaModal.pageCount}</p>
            <p>Judul: {metaModal.title ?? "-"}</p>
            <p>Penulis: {metaModal.author ?? "-"}</p>
            <p>
              Ukuran: {metaModal.pageWidthPt.toFixed(0)} ×{" "}
              {metaModal.pageHeightPt.toFixed(0)} pt
            </p>
            <button
              type="button"
              onClick={() => setMetaModal(null)}
              className="mt-3 rounded bg-[var(--accent-amber)] px-3 py-1 font-semibold text-[var(--accent-text)]"
            >
              Tutup
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
