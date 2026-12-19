import { useEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, GripVertical } from "lucide-react";
import { tauriApi } from "../../services/tauriApi";
import type { ScannedPageDto } from "../../types/bakwan";

interface ScannerMultiPreviewProps {
  pages: ScannedPageDto[];
  selectedIndex: number | null;
  selectedBatchIds: Set<number>;
  enhanceRevision: number;
  disabled: boolean;
  onToggleBatch: (pageId: number) => void;
  onReorder: (fromIndex: number, toIndex: number) => void;
  onOpenPage: (index: number) => void;
  onClose: () => void;
}

function pageThumbSig(p: ScannedPageDto, enhanceRevision: number): string {
  const cornersKey = p.corners
    .map((c) => `${c[0].toFixed(4)},${c[1].toFixed(4)}`)
    .join(";");
  return `${p.id}:${p.scanned}:${p.rotationDeg}:${p.previewDirty}:${enhanceRevision}:${cornersKey}:${JSON.stringify(p.params)}`;
}

export function ScannerMultiPreview({
  pages,
  selectedIndex,
  selectedBatchIds,
  enhanceRevision,
  disabled,
  onToggleBatch,
  onReorder,
  onOpenPage,
  onClose,
}: ScannerMultiPreviewProps) {
  const [filterScannedOnly, setFilterScannedOnly] = useState(false);
  const [thumbs, setThumbs] = useState<Record<number, string>>({});
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const [dropIdx, setDropIdx] = useState<number | null>(null);
  const [dragPos, setDragPos] = useState<{ x: number; y: number } | null>(null);
  const thumbCacheRef = useRef<Map<number, { sig: string; url: string }>>(new Map());
  const rafMoveRef = useRef<number | null>(null);
  const dragIdxRef = useRef<number | null>(null);
  const dropIdxRef = useRef<number | null>(null);
  const onReorderRef = useRef(onReorder);
  onReorderRef.current = onReorder;
  const pagesRef = useRef(pages);
  pagesRef.current = pages;

  useEffect(() => {
    if (dragIdx === null) return;
    const prevSelect = document.body.style.userSelect;
    document.body.style.userSelect = "none";

    const handleMove = (e: PointerEvent) => {
      const cx = e.clientX;
      const cy = e.clientY;
      if (rafMoveRef.current === null) {
        rafMoveRef.current = requestAnimationFrame(() => {
          rafMoveRef.current = null;
          setDragPos({ x: cx, y: cy });
        });
      }
      if (typeof document.elementFromPoint === "function") {
        const hit = document
          .elementFromPoint(cx, cy)
          ?.closest<HTMLElement>("[data-multi-card-idx]");
        const rawIdx = hit?.getAttribute("data-multi-card-idx");
        if (rawIdx !== null && rawIdx !== undefined) {
          const parsed = Number(rawIdx);
          if (Number.isInteger(parsed)) {
            dropIdxRef.current = parsed;
            setDropIdx(parsed);
          }
        }
      }
    };

    const finishDrag = () => {
      if (rafMoveRef.current !== null) {
        cancelAnimationFrame(rafMoveRef.current);
        rafMoveRef.current = null;
      }
      const from = dragIdxRef.current;
      const to = dropIdxRef.current;
      dragIdxRef.current = null;
      dropIdxRef.current = null;
      setDragIdx(null);
      setDropIdx(null);
      setDragPos(null);
      if (from !== null && to !== null && from !== to) {
        onReorderRef.current(from, to);
      }
    };

    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", finishDrag);
    window.addEventListener("pointercancel", finishDrag);
    return () => {
      document.body.style.userSelect = prevSelect;
      if (rafMoveRef.current !== null) {
        cancelAnimationFrame(rafMoveRef.current);
        rafMoveRef.current = null;
      }
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", finishDrag);
      window.removeEventListener("pointercancel", finishDrag);
    };
  }, [dragIdx]);

  useEffect(() => {
    const cache = thumbCacheRef.current;
    return () => {
      for (const entry of cache.values()) {
        URL.revokeObjectURL(entry.url);
      }
      cache.clear();
    };
  }, []);

  const thumbDepsKey = pages
    .map((p) => pageThumbSig(p, enhanceRevision))
    .join("|");

  useEffect(() => {
    let active = true;
    const cache = thumbCacheRef.current;
    const currentPages = pagesRef.current;
    const currentIds = new Set(currentPages.map((p) => p.id));

    for (const [id, entry] of cache.entries()) {
      if (!currentIds.has(id)) {
        URL.revokeObjectURL(entry.url);
        cache.delete(id);
      }
    }

    const toFetch: { page: ScannedPageDto; sig: string }[] = [];
    const nextThumbs: Record<number, string> = {};

    for (const p of currentPages) {
      const sig = pageThumbSig(p, enhanceRevision);
      const existing = cache.get(p.id);
      if (existing && existing.sig === sig) {
        nextThumbs[p.id] = existing.url;
      } else {
        if (existing) {
          URL.revokeObjectURL(existing.url);
          cache.delete(p.id);
        }
        toFetch.push({ page: p, sig });
      }
    }

    setThumbs(nextThumbs);
    if (toFetch.length === 0) return;

    const concurrency = 4;
    let cursor = 0;

    const runWorker = async () => {
      while (active) {
        const idx = cursor++;
        if (idx >= toFetch.length) break;
        const { page, sig } = toFetch[idx];
        try {
          const url = await tauriApi.scannerGetImageUrl(
            page.id,
            page.scanned ? "preview" : "raw",
          );
          if (!active) {
            URL.revokeObjectURL(url);
            return;
          }
          const prev = cache.get(page.id);
          if (prev) URL.revokeObjectURL(prev.url);
          cache.set(page.id, { sig, url });
          setThumbs((curr) => ({ ...curr, [page.id]: url }));
        } catch {
          // Ignore single-thumbnail fetch error; card stays in loading placeholder.
        }
      }
    };

    const workerCount = Math.min(concurrency, toFetch.length);
    void Promise.all(Array.from({ length: workerCount }, () => runWorker()));

    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [thumbDepsKey]);

  const scannedCount = pages.filter((p) => p.scanned).length;
  const visibleItems = pages
    .map((page, origIdx) => ({ page, origIdx }))
    .filter((item) => (!filterScannedOnly ? true : item.page.scanned));

  return (
    <div className="flex h-full w-full flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] px-3 py-2">
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="font-semibold text-[var(--text-primary)]">
            {`Multi Preview · ${pages.length} halaman (${scannedCount} sudah di-scan)`}
          </span>
          <div className="flex items-center gap-1 rounded-md border border-[var(--border-passive)] bg-[var(--bg-canvas)] p-0.5 text-[11px]">
            <button
              type="button"
              onClick={() => setFilterScannedOnly(false)}
              className={`rounded px-2 py-0.5 ${
                !filterScannedOnly
                  ? "bg-[var(--bg-elevated)] font-medium text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)]"
              }`}
            >
              {`Semua (${pages.length})`}
            </button>
            <button
              type="button"
              onClick={() => setFilterScannedOnly(true)}
              className={`rounded px-2 py-0.5 ${
                filterScannedOnly
                  ? "bg-[var(--bg-elevated)] font-medium text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)]"
              }`}
            >
              {`Sudah di-scan (${scannedCount})`}
            </button>
          </div>
        </div>

        <button
          type="button"
          onClick={onClose}
          className="rounded-md border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1 text-xs font-medium text-[var(--text-primary)] hover:border-[var(--border-active)]"
        >
          Tutup Multi Preview
        </button>
      </div>

      {visibleItems.length === 0 ? (
        <div className="flex flex-1 items-center justify-center rounded-lg border border-dashed border-[var(--border-passive)] p-8 text-xs text-[var(--text-secondary)]">
          Belum ada halaman yang selesai di-scan.
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-4 pb-4 md:grid-cols-3 xl:grid-cols-4">
          {visibleItems.map(({ page: p, origIdx }) => {
            const isSelected = selectedIndex === origIdx;
            const isDragging = dragIdx === origIdx;
            const isDropTarget = dropIdx === origIdx && dragIdx !== origIdx;
            return (
              <div
                key={p.id}
                data-multi-card-idx={origIdx}
                style={{ contentVisibility: "auto", containIntrinsicSize: "240px 320px" }}
                className={`flex flex-col overflow-hidden rounded-lg border bg-[var(--bg-panel)] transition-all ${
                  isDropTarget
                    ? "ring-2 ring-[var(--accent-amber)] border-[var(--accent-amber)]"
                    : isDragging
                      ? "scale-[0.98] opacity-55 border-[var(--accent-amber)]"
                      : isSelected
                        ? "border-[var(--accent-amber)]"
                        : "border-[var(--border-passive)] hover:border-[var(--border-active)]"
                }`}
              >
                <div className="flex items-center justify-between gap-1.5 border-b border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2.5 py-1.5 text-[11px]">
                  <div className="flex items-center gap-1.5">
                    <span
                      role="button"
                      tabIndex={disabled ? -1 : 0}
                      aria-label={`Seret untuk ubah urutan ${p.name}`}
                      title="Seret untuk ubah urutan"
                      onPointerDown={(e) => {
                        if (disabled || (e.button !== 0 && e.button !== undefined)) return;
                        e.preventDefault();
                        dragIdxRef.current = origIdx;
                        dropIdxRef.current = origIdx;
                        setDragIdx(origIdx);
                        setDropIdx(origIdx);
                        setDragPos({ x: e.clientX, y: e.clientY });
                      }}
                      className={`flex items-center gap-1 rounded px-1 py-0.5 select-none touch-none ${
                        disabled
                          ? "cursor-not-allowed opacity-40"
                          : "cursor-grab hover:bg-[var(--bg-canvas)] active:cursor-grabbing"
                      }`}
                    >
                      <GripVertical className="h-3.5 w-3.5 shrink-0 text-[var(--text-secondary)]" />
                      <span className="font-semibold text-[var(--accent-amber)]">
                        #{origIdx + 1}
                      </span>
                    </span>
                    <input
                      type="checkbox"
                      checked={selectedBatchIds.has(p.id)}
                      aria-label={`Pilih ${p.name} di multi preview`}
                      onPointerDown={(e) => e.stopPropagation()}
                      onChange={() => onToggleBatch(p.id)}
                      className="h-3.5 w-3.5 shrink-0 accent-[var(--accent-amber)]"
                    />
                  </div>
                  <span
                    className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                      p.scanned
                        ? "bg-emerald-500/15 text-emerald-400"
                        : "bg-amber-500/15 text-amber-300"
                    }`}
                  >
                    {p.scanned ? "Sudah di-scan" : "Belum"}
                  </span>
                </div>

                <button
                  type="button"
                  onClick={() => onOpenPage(origIdx)}
                  className="group relative flex aspect-[210/297] w-full items-center justify-center overflow-hidden bg-[var(--bg-canvas)] p-2"
                  title={`Buka ${p.name}`}
                >
                  {thumbs[p.id] ? (
                    <img
                      src={thumbs[p.id]}
                      alt={p.name}
                      loading="lazy"
                      decoding="async"
                      className="h-full w-full rounded border border-[var(--border-passive)] object-contain shadow-sm transition-transform group-hover:scale-[1.02]"
                    />
                  ) : (
                    <span className="text-[11px] text-[var(--text-secondary)]">
                      Memuat...
                    </span>
                  )}
                </button>

                <div className="flex flex-col gap-1.5 border-t border-[var(--border-passive)] p-2 text-xs">
                  <div className="flex items-center justify-between gap-1">
                    <span className="truncate font-medium text-[var(--text-primary)]">
                      {p.name}
                    </span>
                    <button
                      type="button"
                      onClick={() => onOpenPage(origIdx)}
                      className="shrink-0 rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] text-[var(--text-primary)] hover:border-[var(--accent-amber)]"
                    >
                      Buka
                    </button>
                  </div>

                  <div className="flex items-center justify-between gap-1">
                    <div className="flex items-center gap-1">
                      <button
                        type="button"
                        disabled={disabled || origIdx === 0}
                        onClick={() => onReorder(origIdx, origIdx - 1)}
                        title="Geser posisi ke kiri"
                        className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] p-1 text-[var(--text-primary)] disabled:opacity-35"
                      >
                        <ChevronLeft className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        disabled={disabled || origIdx >= pages.length - 1}
                        onClick={() => onReorder(origIdx, origIdx + 1)}
                        title="Geser posisi ke kanan"
                        className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] p-1 text-[var(--text-primary)] disabled:opacity-35"
                      >
                        <ChevronRight className="h-3 w-3" />
                      </button>
                    </div>

                    <label className="flex items-center gap-1 text-[10px] text-[var(--text-secondary)]">
                      <span>Posisi</span>
                      <select
                        aria-label={`Posisi ${p.name}`}
                        disabled={disabled}
                        value={origIdx}
                        onChange={(e) => {
                          const targetIdx = Number(e.target.value);
                          if (targetIdx !== origIdx) {
                            onReorder(origIdx, targetIdx);
                          }
                        }}
                        className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-1.5 py-0.5 text-[11px] text-[var(--text-primary)] disabled:opacity-40"
                      >
                        {pages.map((_, posIdx) => (
                          <option key={posIdx} value={posIdx}>
                            {posIdx + 1}
                          </option>
                        ))}
                      </select>
                    </label>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {dragIdx !== null && dragPos && (
        <div
          className="pointer-events-none fixed left-0 top-0 z-50 rounded-md border border-[var(--accent-amber)] bg-[var(--bg-panel)] px-2.5 py-1 text-xs font-semibold text-[var(--accent-amber)] shadow-lg"
          style={{
            transform: `translate3d(${dragPos.x + 12}px, ${dragPos.y + 12}px, 0)`,
            willChange: "transform",
          }}
        >
          {`Pindah #${dragIdx + 1} → #${(dropIdx ?? dragIdx) + 1}`}
        </div>
      )}
    </div>
  );
}
