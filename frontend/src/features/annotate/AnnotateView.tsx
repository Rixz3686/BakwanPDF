import { useEffect, useRef, useState } from "react";
import { FolderInput, Save, Trash2 } from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { useActivePdfSource } from "../../hooks/useActivePdfSource";
import { defaultBakwanFileName } from "../../utils/filename";
import type {
  AnnotationItem,
  PageNumberPosition,
  ToolkitStateDto,
} from "../../types/bakwan";

function rgbCss(rgb: [number, number, number], alpha = 1): string {
  const r = Math.round(Math.min(1, Math.max(0, rgb[0])) * 255);
  const g = Math.round(Math.min(1, Math.max(0, rgb[1])) * 255);
  const b = Math.round(Math.min(1, Math.max(0, rgb[2])) * 255);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function clamp01(v: number): number {
  return Math.min(1, Math.max(0, v));
}

function isResizable(it: AnnotationItem): it is Extract<
  AnnotationItem,
  { wNorm: number; hNorm: number }
> {
  return "wNorm" in it && "hNorm" in it;
}

function detectImageMime(bytes: number[]): string {
  if (bytes[0] === 0xff && bytes[1] === 0xd8) return "image/jpeg";
  if (bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46) return "image/webp";
  return "image/png";
}

interface AnnotateViewProps {
  toolkit: ToolkitStateDto;
  onImportPdf: (paths: string[]) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

type ToolKind =
  | "text"
  | "highlight"
  | "underline"
  | "strikethrough"
  | "rect"
  | "circle"
  | "line"
  | "arrow"
  | "freehand"
  | "stickyNote"
  | "redactionBox";

export function AnnotateView({
  toolkit,
  onImportPdf,
  onNotify,
}: AnnotateViewProps) {
  const [tab, setTab] = useState<"canvas" | "watermark" | "numbers" | "header">("canvas");
  const [inputPath, setInputPath] = useState(toolkit.sources[toolkit.sources.length - 1]?.path ?? "");
  const [pageIdx, setPageIdx] = useState(0);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [tool, setTool] = useState<ToolKind>("highlight");
  const [colorHex, setColorHex] = useState("#F5A623");
  const [opacity, setOpacity] = useState(0.5);
  const [textInput, setTextInput] = useState("Catatan");
  const [items, setItems] = useState<AnnotationItem[]>([]);
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const itemsRef = useRef<AnnotationItem[]>(items);
  itemsRef.current = items;
  const addItem = (item: AnnotationItem) => {
    const next = [...itemsRef.current, item];
    itemsRef.current = next;
    setItems(next);
    setSelectedIdx(next.length - 1);
  };
  const [drawingPts, setDrawingPts] = useState<[number, number][]>([]);
  const sigCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const stampInputRef = useRef<HTMLInputElement | null>(null);
  const overlayRef = useRef<HTMLDivElement | null>(null);
  const dragRef = useRef<{
    idx: number;
    mode: "move" | "resize";
    startX: number;
    startY: number;
    origItem: AnnotationItem;
    moved: boolean;
  } | null>(null);
  const justDraggedRef = useRef(false);
  const [sigDrawing, setSigDrawing] = useState(false);
  const [sigHasInk, setSigHasInk] = useState(false);
  const [stampUrls, setStampUrls] = useState<Map<number, string>>(() => new Map());
  const urlCacheRef = useRef<WeakMap<AnnotationItem, string>>(new WeakMap());

  useEffect(() => {
    const cache = urlCacheRef.current;
    const next = new Map<number, string>();
    const liveUrls = new Set<string>();
    items.forEach((it, idx) => {
      if (it.type !== "imageStamp" && it.type !== "signatureStamp") return;
      let u = cache.get(it);
      if (!u) {
        const blob = new Blob([new Uint8Array(it.pngBytes)], {
          type: detectImageMime(it.pngBytes),
        });
        u = URL.createObjectURL(blob);
        cache.set(it, u);
      }
      next.set(idx, u);
      liveUrls.add(u);
    });
    setStampUrls((prev) => {
      for (const oldUrl of prev.values()) {
        if (!liveUrls.has(oldUrl)) URL.revokeObjectURL(oldUrl);
      }
      return next;
    });
  }, [items]);

  useEffect(() => {
    return () => {
      setStampUrls((prev) => {
        for (const u of prev.values()) URL.revokeObjectURL(u);
        return new Map();
      });
    };
  }, []);

  const [wmText, setWmText] = useState("CONFIDENTIAL");
  const [wmOpacity, setWmOpacity] = useState(0.3);
  const [wmAngle, setWmAngle] = useState(45);
  const [pnPos, setPnPos] = useState<PageNumberPosition>("bottomCenter");
  const [pnFmt, setPnFmt] = useState("Hal {n} / {total}");
  const [hfHead, setHfHead] = useState({ left: "", center: "BakwanPDF", right: "" });
  const [hfFoot, setHfFoot] = useState({ left: "", center: "", right: "{n}/{total}" });

  const { setSelectedSourceId, activeSource } = useActivePdfSource(toolkit.sources);

  useEffect(() => {
    setPageIdx(0);
    setSelectedIdx(null);
    if (activeSource?.path) setInputPath(activeSource.path);
  }, [activeSource?.id, activeSource?.path]);

  useEffect(() => {
    if (!activeSource) return;
    let active = true;
    let objUrl: string | null = null;
    tauriApi
      .toolkitRenderPageUrl(activeSource.id, pageIdx, 900)
      .then((u) => {
        if (!active) {
          URL.revokeObjectURL(u);
          return;
        }
        objUrl = u;
        setPreviewUrl(u);
      })
      .catch(() => {});
    return () => {
      active = false;
      if (objUrl) URL.revokeObjectURL(objUrl);
    };
  }, [activeSource, pageIdx]);

  const hexToRgb = (hex: string): [number, number, number] => {
    const clean = hex.replace("#", "");
    const r = parseInt(clean.slice(0, 2) || "ff", 16) / 255;
    const g = parseInt(clean.slice(2, 4) || "a6", 16) / 255;
    const b = parseInt(clean.slice(4, 6) || "23", 16) / 255;
    return [r, g, b];
  };

  const handleCanvasClick = (e: React.PointerEvent<HTMLDivElement>) => {
    if (justDraggedRef.current) {
      justDraggedRef.current = false;
      return;
    }
    if (tool === "freehand") return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = clamp01((e.clientX - rect.left) / rect.width);
    const y = clamp01((e.clientY - rect.top) / rect.height);
    const rgb = hexToRgb(colorHex);

    let newItem: AnnotationItem | null = null;
    if (tool === "text") {
      newItem = { type: "text", pageIndex: pageIdx, xNorm: x, yNorm: y, text: textInput || "Teks", fontSize: 16, colorRgb: rgb, opacity: 1 };
    } else if (tool === "stickyNote") {
      newItem = { type: "stickyNote", pageIndex: pageIdx, xNorm: x, yNorm: y, text: textInput || "Catatan" };
    } else if (tool === "highlight" || tool === "rect" || tool === "circle" || tool === "redactionBox") {
      newItem =
        tool === "redactionBox"
          ? { type: "redactionBox", pageIndex: pageIdx, xNorm: x, yNorm: y, wNorm: 0.22, hNorm: 0.06 }
          : tool === "highlight"
            ? { type: "highlight", pageIndex: pageIdx, xNorm: x, yNorm: y, wNorm: 0.25, hNorm: 0.04, colorRgb: rgb, opacity }
            : { type: tool, pageIndex: pageIdx, xNorm: x, yNorm: y, wNorm: 0.2, hNorm: 0.12, colorRgb: rgb, strokeWidth: 2, opacity };
    } else if (tool === "underline" || tool === "strikethrough") {
      newItem = { type: tool, pageIndex: pageIdx, xNorm: x, yNorm: y, wNorm: 0.25, colorRgb: rgb };
    } else if (tool === "line" || tool === "arrow") {
      newItem = { type: tool, pageIndex: pageIdx, x1Norm: x, y1Norm: y, x2Norm: Math.min(1, x + 0.2), y2Norm: y, colorRgb: rgb, strokeWidth: 2 };
    }
    if (newItem) {
      const added = newItem;
      addItem(added);
    }
  };

  const handleItemPointerDown = (
    e: React.PointerEvent,
    idx: number,
    mode: "move" | "resize",
  ) => {
    e.stopPropagation();
    const target = overlayRef.current;
    if (!target) return;
    const rect = target.getBoundingClientRect();
    const it = items[idx];
    if (!it) return;
    setSelectedIdx(idx);
    dragRef.current = {
      idx,
      mode,
      startX: (e.clientX - rect.left) / rect.width,
      startY: (e.clientY - rect.top) / rect.height,
      origItem: it,
      moved: false,
    };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  };

  const handleOverlayPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (drag) {
      const rect = e.currentTarget.getBoundingClientRect();
      const curX = (e.clientX - rect.left) / rect.width;
      const curY = (e.clientY - rect.top) / rect.height;
      const dx = curX - drag.startX;
      const dy = curY - drag.startY;
      if (Math.abs(dx) > 0.002 || Math.abs(dy) > 0.002) {
        drag.moved = true;
      }
      const orig = drag.origItem;
      let updated: AnnotationItem = orig;
      if (drag.mode === "move") {
        if ("xNorm" in orig && "yNorm" in orig) {
          const maxW = "wNorm" in orig ? orig.wNorm : 0;
          const maxH = "hNorm" in orig ? orig.hNorm : 0;
          updated = {
            ...orig,
            xNorm: Math.min(Math.max(0, 1 - maxW), Math.max(0, orig.xNorm + dx)),
            yNorm: Math.min(Math.max(0, 1 - maxH), Math.max(0, orig.yNorm + dy)),
          };
        } else if ("x1Norm" in orig && "y1Norm" in orig && "x2Norm" in orig && "y2Norm" in orig) {
          updated = {
            ...orig,
            x1Norm: clamp01(orig.x1Norm + dx),
            y1Norm: clamp01(orig.y1Norm + dy),
            x2Norm: clamp01(orig.x2Norm + dx),
            y2Norm: clamp01(orig.y2Norm + dy),
          };
        }
      } else if (drag.mode === "resize" && isResizable(orig)) {
        updated = {
          ...orig,
          wNorm: Math.max(0.03, Math.min(1 - orig.xNorm, orig.wNorm + dx)),
          hNorm: Math.max(0.02, Math.min(1 - orig.yNorm, orig.hNorm + dy)),
        };
      }
      setItems((prev) => prev.map((item, i) => (i === drag.idx ? updated : item)));
      return;
    }
    if (tool !== "freehand" || drawingPts.length === 0) return;
    const r = e.currentTarget.getBoundingClientRect();
    setDrawingPts((prev) => [...prev, [clamp01((e.clientX - r.left) / r.width), clamp01((e.clientY - r.top) / r.height)]]);
  };

  const handleOverlayPointerUp = () => {
    if (dragRef.current) {
      if (dragRef.current.moved) {
        justDraggedRef.current = true;
      }
      dragRef.current = null;
      return;
    }
    if (tool === "freehand" && drawingPts.length >= 2) {
      const pts = drawingPts;
      addItem({ type: "freehand", pageIndex: pageIdx, points: pts, colorRgb: hexToRgb(colorHex), strokeWidth: 2, opacity });
    }
    setDrawingPts([]);
  };

  const handleBakeAnnotations = async () => {
    if (!inputPath || items.length === 0) return;
    const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (!out) return;
    try {
      await tauriApi.pdfApplyAnnotations(inputPath, out, items);
      onNotify(`Anotasi disimpan ke ${out}`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleAddSignatureFromPad = () => {
    if (!sigHasInk) {
      onNotify("Gambar tanda tangan terlebih dahulu di kanvas", true);
      return;
    }
    const c = sigCanvasRef.current;
    if (!c) return;
    c.toBlob((blob) => {
      if (!blob) return;
      blob.arrayBuffer().then((buf) => {
        const stamp: AnnotationItem = {
          type: "signatureStamp",
          pageIndex: pageIdx,
          xNorm: 0.6,
          yNorm: 0.75,
          wNorm: 0.25,
          hNorm: 0.1,
          pngBytes: Array.from(new Uint8Array(buf)),
        };
        addItem(stamp);
        onNotify("Tanda tangan ditambahkan ke daftar anotasi");
      }).catch((err) => onNotify(`Gagal membuat tanda tangan: ${String(err)}`, true));
    }, "image/png");
  };

  const handleUploadImageStamp = () => {
    stampInputRef.current?.click();
  };

  const handleStampFileSelected = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    try {
      const buf = await file.arrayBuffer();
      const stamp: AnnotationItem = {
        type: "imageStamp",
        pageIndex: pageIdx,
        xNorm: 0.1,
        yNorm: 0.1,
        wNorm: 0.25,
        hNorm: 0.15,
        pngBytes: Array.from(new Uint8Array(buf)),
      };
      addItem(stamp);
      onNotify(`Stamp "${file.name}" ditambahkan ke halaman ${pageIdx + 1}`);
    } catch (err) {
      onNotify(`Gagal membaca gambar stamp: ${String(err)}`, true);
    }
  };

  return (
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg-canvas)] text-xs">
      <div className="flex flex-wrap items-center gap-2 border-b border-[var(--border-passive)] bg-[var(--bg-panel)] px-3 py-2">
        <button
          type="button"
          onClick={async () => {
            const p = await open({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
            if (typeof p === "string") {
              setInputPath(p);
              onImportPdf([p]);
            }
          }}
          className="flex items-center gap-1.5 rounded bg-[var(--bg-elevated)] px-2.5 py-1 font-medium"
        >
          <FolderInput className="h-3.5 w-3.5" />
          Pilih PDF
        </button>

        {toolkit.sources.length > 1 && (
          <select
            aria-label="Pilih Dokumen PDF"
            value={activeSource?.id ?? ""}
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

        {(["canvas", "watermark", "numbers", "header"] as const).map((tb) => (
          <button
            key={tb}
            type="button"
            onClick={() => setTab(tb)}
            className={`rounded px-2.5 py-1 capitalize ${
              tab === tb ? "bg-[var(--accent-amber)] font-semibold text-[var(--accent-text)]" : "border border-[var(--border-passive)]"
            }`}
          >
            {tb === "canvas" ? "Anotasi & TTD" : tb === "numbers" ? "Nomor Halaman" : tb === "header" ? "Header & Footer" : "Watermark"}
          </button>
        ))}
      </div>

      {tab === "canvas" ? (
        <div className="flex flex-1 overflow-hidden">
          <aside className="flex w-64 shrink-0 flex-col gap-2 overflow-y-auto border-r border-[var(--border-passive)] bg-[var(--bg-panel)] p-3">
            <label className="flex flex-col gap-1">
              <span>Alat Anotasi</span>
              <select value={tool} onChange={(e) => setTool(e.target.value as ToolKind)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1">
                <option value="highlight">Highlight</option>
                <option value="text">Tambah Teks</option>
                <option value="underline">Garis Bawah</option>
                <option value="strikethrough">Coret (Strike)</option>
                <option value="rect">Kotak</option>
                <option value="circle">Lingkaran</option>
                <option value="line">Garis</option>
                <option value="arrow">Panah</option>
                <option value="freehand">Gambar Bebas</option>
                <option value="stickyNote">Sticky Note</option>
                <option value="redactionBox">Kotak Hitam</option>
              </select>
            </label>
            <input value={textInput} onChange={(e) => setTextInput(e.target.value)} placeholder="Isi teks / catatan" className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
            <div className="flex items-center gap-2">
              <input type="color" value={colorHex} onChange={(e) => setColorHex(e.target.value)} />
              <span>Opasitas {Math.round(opacity * 100)}%</span>
              <input type="range" min={0.1} max={1} step={0.1} value={opacity} onChange={(e) => setOpacity(Number(e.target.value))} className="w-20" />
            </div>

            <div className="border-t border-[var(--border-passive)] pt-2">
              <p className="mb-1 font-semibold">Kanvas Tanda Tangan</p>
              <canvas
                ref={sigCanvasRef}
                width={210}
                height={70}
                onPointerDown={(e) => {
                  setSigDrawing(true);
                  setSigHasInk(true);
                  const ctx = e.currentTarget.getContext("2d");
                  const r = e.currentTarget.getBoundingClientRect();
                  if (ctx) {
                    ctx.strokeStyle = "#111827";
                    ctx.lineWidth = 2;
                    ctx.beginPath();
                    ctx.moveTo(e.clientX - r.left, e.clientY - r.top);
                  }
                }}
                onPointerMove={(e) => {
                  if (!sigDrawing) return;
                  setSigHasInk(true);
                  const ctx = e.currentTarget.getContext("2d");
                  const r = e.currentTarget.getBoundingClientRect();
                  if (ctx) {
                    ctx.lineTo(e.clientX - r.left, e.clientY - r.top);
                    ctx.stroke();
                  }
                }}
                onPointerUp={() => setSigDrawing(false)}
                className="rounded border border-[var(--border-passive)] bg-white"
              />
              <input
                ref={stampInputRef}
                type="file"
                accept="image/png,image/jpeg,image/webp"
                className="hidden"
                onChange={handleStampFileSelected}
              />
              <div className="mt-1 flex gap-1">
                <button type="button" onClick={handleAddSignatureFromPad} className="rounded bg-[var(--bg-elevated)] px-2 py-1">Sisipkan TTD</button>
                <button
                  type="button"
                  onClick={() => {
                    sigCanvasRef.current?.getContext("2d")?.clearRect(0, 0, 210, 70);
                    setSigHasInk(false);
                  }}
                  className="rounded border border-[var(--border-passive)] px-2 py-1"
                >
                  Hapus
                </button>
                <button type="button" onClick={handleUploadImageStamp} className="rounded border border-[var(--border-passive)] px-2 py-1">Stamp</button>
              </div>
            </div>

            <div className="flex-1 overflow-y-auto border-t border-[var(--border-passive)] pt-2">
              <p className="mb-1 font-semibold">Daftar Anotasi ({items.length})</p>
              {items.map((it, i) => (
                <div
                  key={i}
                  onClick={() => {
                    setSelectedIdx(i);
                    if (it.pageIndex !== pageIdx) setPageIdx(it.pageIndex);
                  }}
                  className={`mb-1 flex cursor-pointer items-center justify-between rounded px-2 py-1 ${
                    selectedIdx === i
                      ? "border border-[var(--accent-amber)] bg-[var(--bg-elevated)]"
                      : "bg-[var(--bg-canvas)]"
                  }`}
                >
                  <span>#{i + 1} {it.type} (H{it.pageIndex + 1})</span>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setItems((prev) => prev.filter((_, idx) => idx !== i));
                      setSelectedIdx((cur) => (cur === i ? null : cur !== null && cur > i ? cur - 1 : cur));
                    }}
                    className="text-[var(--danger-text)]"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              ))}
            </div>

            <button type="button" disabled={!inputPath || items.length === 0} onClick={handleBakeAnnotations} className="flex items-center justify-center gap-1.5 rounded bg-[var(--accent-amber)] px-3 py-2 font-semibold text-[var(--accent-text)] disabled:opacity-40">
              <Save className="h-3.5 w-3.5" />
              Simpan PDF Anotasi
            </button>
          </aside>

          <main className="flex flex-1 flex-col items-center justify-center overflow-auto p-4">
            {activeSource && (
              <div className="mb-2 flex items-center gap-2">
                <button type="button" disabled={pageIdx <= 0} onClick={() => setPageIdx((p) => p - 1)} className="rounded border border-[var(--border-passive)] px-2 py-0.5">Prev</button>
                <span>Hal {pageIdx + 1} / {activeSource.pageCount}</span>
                <button type="button" disabled={pageIdx >= activeSource.pageCount - 1} onClick={() => setPageIdx((p) => p + 1)} className="rounded border border-[var(--border-passive)] px-2 py-0.5">Next</button>
              </div>
            )}
            {previewUrl ? (
              <div
                ref={overlayRef}
                onClick={handleCanvasClick}
                onPointerDown={(e) => {
                  if (tool !== "freehand" || dragRef.current) return;
                  const r = e.currentTarget.getBoundingClientRect();
                  setDrawingPts([[clamp01((e.clientX - r.left) / r.width), clamp01((e.clientY - r.top) / r.height)]]);
                }}
                onPointerMove={handleOverlayPointerMove}
                onPointerUp={handleOverlayPointerUp}
                onPointerCancel={handleOverlayPointerUp}
                className="relative inline-block cursor-crosshair select-none"
              >
                <img src={previewUrl} alt="Halaman Anotasi" draggable={false} className="max-h-[74vh] rounded border border-[var(--border-passive)] shadow-lg" />
                <div className="absolute inset-0 overflow-hidden rounded">
                  <svg
                    viewBox="0 0 100 100"
                    preserveAspectRatio="none"
                    className="pointer-events-none absolute inset-0 h-full w-full"
                  >
                    <defs>
                      {items.map((it, idx) =>
                        it.type === "arrow" && it.pageIndex === pageIdx ? (
                          <marker
                            key={`m-${idx}`}
                            id={`ann-arrow-${idx}`}
                            markerWidth="6"
                            markerHeight="6"
                            refX="5"
                            refY="3"
                            orient="auto"
                          >
                            <path d="M0,0 L6,3 L0,6 Z" fill={rgbCss(it.colorRgb)} />
                          </marker>
                        ) : null,
                      )}
                    </defs>
                    {items.map((it, idx) => {
                      if (it.pageIndex !== pageIdx) return null;
                      if (it.type === "line" || it.type === "arrow") {
                        return (
                          <line
                            key={idx}
                            x1={it.x1Norm * 100}
                            y1={it.y1Norm * 100}
                            x2={it.x2Norm * 100}
                            y2={it.y2Norm * 100}
                            stroke={rgbCss(it.colorRgb)}
                            strokeWidth={Math.max(0.4, it.strokeWidth * 0.25)}
                            markerEnd={it.type === "arrow" ? `url(#ann-arrow-${idx})` : undefined}
                          />
                        );
                      }
                      if (it.type === "freehand" && it.points.length >= 2) {
                        return (
                          <polyline
                            key={idx}
                            fill="none"
                            stroke={rgbCss(it.colorRgb, it.opacity)}
                            strokeWidth={Math.max(0.4, it.strokeWidth * 0.25)}
                            strokeLinecap="round"
                            strokeLinejoin="round"
                            points={it.points.map(([px, py]) => `${px * 100},${py * 100}`).join(" ")}
                          />
                        );
                      }
                      return null;
                    })}
                    {drawingPts.length >= 2 && (
                      <polyline
                        fill="none"
                        stroke={rgbCss(hexToRgb(colorHex), opacity)}
                        strokeWidth={0.5}
                        strokeLinecap="round"
                        strokeLinejoin="round"
                        points={drawingPts.map(([px, py]) => `${px * 100},${py * 100}`).join(" ")}
                      />
                    )}
                  </svg>

                  {items.map((it, idx) => {
                    if (it.pageIndex !== pageIdx) return null;
                    const isSelected = selectedIdx === idx;
                    const ringCls = isSelected ? "ring-2 ring-[var(--accent-amber)]" : "";
                    const resizeHandle = isSelected && isResizable(it) ? (
                      <div
                        onPointerDown={(e) => handleItemPointerDown(e, idx, "resize")}
                        className="absolute -bottom-1.5 -right-1.5 h-3 w-3 cursor-nwse-resize rounded-sm border border-black bg-[var(--accent-amber)]"
                      />
                    ) : null;

                    if (it.type === "imageStamp" || it.type === "signatureStamp") {
                      const url = stampUrls.get(idx);
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                            width: `${it.wNorm * 100}%`,
                            height: `${it.hNorm * 100}%`,
                          }}
                          className={`absolute cursor-move ${ringCls}`}
                        >
                          {url && <img src={url} alt={it.type} draggable={false} className="pointer-events-none h-full w-full object-fill" />}
                          {resizeHandle}
                        </div>
                      );
                    }

                    if (it.type === "highlight") {
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                            width: `${it.wNorm * 100}%`,
                            height: `${it.hNorm * 100}%`,
                            backgroundColor: rgbCss(it.colorRgb, it.opacity),
                          }}
                          className={`absolute cursor-move ${ringCls}`}
                        >
                          {resizeHandle}
                        </div>
                      );
                    }

                    if (it.type === "rect" || it.type === "circle") {
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                            width: `${it.wNorm * 100}%`,
                            height: `${it.hNorm * 100}%`,
                            borderColor: rgbCss(it.colorRgb, it.opacity),
                            borderWidth: `${Math.max(1, it.strokeWidth)}px`,
                            borderStyle: "solid",
                          }}
                          className={`absolute cursor-move ${it.type === "circle" ? "rounded-full" : ""} ${ringCls}`}
                        >
                          {resizeHandle}
                        </div>
                      );
                    }

                    if (it.type === "redactionBox") {
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                            width: `${it.wNorm * 100}%`,
                            height: `${it.hNorm * 100}%`,
                          }}
                          className={`absolute cursor-move bg-black ${ringCls}`}
                        >
                          {resizeHandle}
                        </div>
                      );
                    }

                    if (it.type === "underline" || it.type === "strikethrough") {
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                            width: `${it.wNorm * 100}%`,
                            height: "2px",
                            backgroundColor: rgbCss(it.colorRgb),
                          }}
                          className={`absolute cursor-move ${ringCls}`}
                        />
                      );
                    }

                    if (it.type === "text") {
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                            color: rgbCss(it.colorRgb, it.opacity),
                            fontSize: `${Math.max(10, Math.round(it.fontSize * 0.85))}px`,
                          }}
                          className={`absolute cursor-move whitespace-nowrap font-medium leading-none ${ringCls}`}
                        >
                          {it.text}
                        </div>
                      );
                    }

                    if (it.type === "stickyNote") {
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{
                            left: `${it.xNorm * 100}%`,
                            top: `${it.yNorm * 100}%`,
                          }}
                          className={`absolute max-w-[160px] cursor-move rounded border border-amber-500 bg-amber-200 px-1.5 py-1 text-[10px] text-neutral-900 shadow ${ringCls}`}
                        >
                          {it.text}
                        </div>
                      );
                    }

                    if (it.type === "line" || it.type === "arrow") {
                      const handleX = (it.x1Norm + it.x2Norm) / 2;
                      const handleY = (it.y1Norm + it.y2Norm) / 2;
                      return (
                        <div
                          key={idx}
                          onPointerDown={(e) => handleItemPointerDown(e, idx, "move")}
                          onClick={(e) => e.stopPropagation()}
                          style={{ left: `${handleX * 100}%`, top: `${handleY * 100}%` }}
                          className={`absolute h-3 w-3 -translate-x-1/2 -translate-y-1/2 cursor-move rounded-full ${
                            isSelected ? "bg-[var(--accent-amber)] ring-1 ring-black" : "bg-transparent hover:bg-[var(--accent-amber)]/60"
                          }`}
                        />
                      );
                    }

                    return null;
                  })}
                </div>
              </div>
            ) : (
              <p className="text-[var(--text-secondary)]">Pilih atau buka PDF untuk mulai memberi anotasi.</p>
            )}
          </main>
        </div>
      ) : (
        <div className="max-w-lg p-6">
          {tab === "watermark" && (
            <div className="flex flex-col gap-3 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
              <h3 className="text-sm font-semibold">Watermark Teks</h3>
              <input value={wmText} onChange={(e) => setWmText(e.target.value)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
              <label>Opasitas ({wmOpacity}) <input type="range" min={0.1} max={1} step={0.05} value={wmOpacity} onChange={(e) => setWmOpacity(Number(e.target.value))} /></label>
              <label>Sudut ({wmAngle}°) <input type="range" min={-90} max={90} step={5} value={wmAngle} onChange={(e) => setWmAngle(Number(e.target.value))} /></label>
              <button
                type="button"
                disabled={!inputPath}
                onClick={async () => {
                  const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                  if (!out) return;
                  tauriApi
                    .pdfApplyWatermark(inputPath, out, { text: wmText, opacity: wmOpacity, angleDeg: wmAngle, fontSize: 48, colorRgb: [0.8, 0.1, 0.1], pages: null })
                    .then(() => onNotify(`Watermark disimpan ke ${out}`))
                    .catch((e) => onNotify(String(e), true));
                }}
                className="w-fit rounded bg-[var(--accent-amber)] px-4 py-1.5 font-semibold text-[var(--accent-text)] disabled:opacity-40"
              >
                Terapkan Watermark
              </button>
            </div>
          )}

          {tab === "numbers" && (
            <div className="flex flex-col gap-3 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
              <h3 className="text-sm font-semibold">Penomoran Halaman</h3>
              <select value={pnPos} onChange={(e) => setPnPos(e.target.value as PageNumberPosition)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1">
                <option value="bottomCenter">Bawah Tengah</option>
                <option value="bottomRight">Bawah Kanan</option>
                <option value="bottomLeft">Bawah Kiri</option>
                <option value="topCenter">Atas Tengah</option>
                <option value="topRight">Atas Kanan</option>
              </select>
              <input value={pnFmt} onChange={(e) => setPnFmt(e.target.value)} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
              <button
                type="button"
                disabled={!inputPath}
                onClick={async () => {
                  const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                  if (!out) return;
                  tauriApi
                    .pdfApplyPageNumbers(inputPath, out, { position: pnPos, format: pnFmt, startNumber: 1, fontSize: 10 })
                    .then(() => onNotify(`Nomor halaman disimpan ke ${out}`))
                    .catch((e) => onNotify(String(e), true));
                }}
                className="w-fit rounded bg-[var(--accent-amber)] px-4 py-1.5 font-semibold text-[var(--accent-text)] disabled:opacity-40"
              >
                Terapkan Nomor Halaman
              </button>
            </div>
          )}

          {tab === "header" && (
            <div className="flex flex-col gap-3 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4">
              <h3 className="text-sm font-semibold">Header & Footer</h3>
              <div className="grid grid-cols-3 gap-2">
                <input placeholder="Header Kiri" value={hfHead.left} onChange={(e) => setHfHead({ ...hfHead, left: e.target.value })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
                <input placeholder="Header Tengah" value={hfHead.center} onChange={(e) => setHfHead({ ...hfHead, center: e.target.value })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
                <input placeholder="Header Kanan" value={hfHead.right} onChange={(e) => setHfHead({ ...hfHead, right: e.target.value })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
                <input placeholder="Footer Kiri" value={hfFoot.left} onChange={(e) => setHfFoot({ ...hfFoot, left: e.target.value })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
                <input placeholder="Footer Tengah" value={hfFoot.center} onChange={(e) => setHfFoot({ ...hfFoot, center: e.target.value })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
                <input placeholder="Footer Kanan" value={hfFoot.right} onChange={(e) => setHfFoot({ ...hfFoot, right: e.target.value })} className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1" />
              </div>
              <button
                type="button"
                disabled={!inputPath}
                onClick={async () => {
                  const out = await save({ defaultPath: defaultBakwanFileName("pdf"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
                  if (!out) return;
                  tauriApi
                    .pdfApplyHeaderFooter(inputPath, out, {
                      headerLeft: hfHead.left,
                      headerCenter: hfHead.center,
                      headerRight: hfHead.right,
                      footerLeft: hfFoot.left,
                      footerCenter: hfFoot.center,
                      footerRight: hfFoot.right,
                      fontSize: 9,
                    })
                    .then(() => onNotify(`Header & Footer disimpan ke ${out}`))
                    .catch((e) => onNotify(String(e), true));
                }}
                className="w-fit rounded bg-[var(--accent-amber)] px-4 py-1.5 font-semibold text-[var(--accent-text)] disabled:opacity-40"
              >
                Terapkan Header & Footer
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
