import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { BatchView } from "../features/batch/BatchView";
import { WorkspaceView } from "../features/workspace/WorkspaceView";
import { AnnotateView } from "../features/annotate/AnnotateView";
import { OcrDrawer } from "../features/ocr/OcrDrawer";
import { useKeyboardShortcuts } from "../hooks/useKeyboardShortcuts";
import { NavRail } from "../components/NavRail";
import { StatusBar } from "../components/StatusBar";
import { TopBar } from "../components/TopBar";
import { OptimizeView } from "../features/optimize/OptimizeView";
import { PdfToolkitView } from "../features/pdf-tools/PdfToolkitView";
import { ScannerView } from "../features/scanner/ScannerView";
import { SecurityView } from "../features/security/SecurityView";
import { SettingsView } from "../features/settings/SettingsView";
import { ToolsView } from "../features/tools/ToolsView";
import { defaultBakwanFileName } from "../utils/filename";
import type { AppSettings, ScannerStateDto, ToolkitStateDto } from "../types/bakwan";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockResolvedValue({}),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn().mockResolvedValue(null),
  save: vi.fn().mockResolvedValue(null),
}));

const flush = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });

describe("BakwanPDF UI components", () => {
  it("TopBar fires Undo/Redo and NavRail switches all modes", () => {
    const onModeChange = vi.fn();
    const onUndo = vi.fn();
    const onRedo = vi.fn();

    render(
      <>
        <TopBar
          mode="PdfToolkit"
          activeDocLabel="sample.pdf · 3 halaman"
          canUndo={true}
          canRedo={false}
          onUndo={onUndo}
          onRedo={onRedo}
        />
        <NavRail mode="PdfToolkit" lang="id" onModeChange={onModeChange} />
      </>,
    );

    fireEvent.click(screen.getByText("Scanner"));
    expect(onModeChange).toHaveBeenCalledWith("Scanner");
    fireEvent.click(screen.getByText("Pengaturan"));
    expect(onModeChange).toHaveBeenCalledWith("Settings");

    fireEvent.click(screen.getByText("Undo"));
    expect(onUndo).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Redo").closest("button")).toBeDisabled();
  });

  it("StatusBar displays PDFium/OCR status and job cancel button", () => {
    const onCancelJob = vi.fn();
    render(
      <StatusBar
        leftSummary="4 halaman (1 dipilih)"
        statusMessage="Siap"
        statusIsError={false}
        engineStatus={{
          pdfiumAvailable: true,
          ocr: {
            pdfiumTextAvailable: true,
            tesseractAvailable: false,
            tesseractVersion: null,
            availableLanguages: [],
          },
        }}
        jobProgress={{
          jobId: "job-1",
          stage: "ocr",
          current: 2,
          total: 4,
          message: "Memproses 2/4",
        }}
        onCancelJob={onCancelJob}
      />,
    );

    expect(screen.getByText("PDFium Aktif")).toBeInTheDocument();
    expect(screen.getByText("OCR: PDFium Teks")).toBeInTheDocument();
    fireEvent.click(screen.getByText("Batal"));
    expect(onCancelJob).toHaveBeenCalledWith("job-1");
  });

  it("PdfToolkitView renders 5 ribbon cards and empty state", () => {
    const toolkit: ToolkitStateDto = {
      sources: [],
      pages: [],
      selected: [],
      rangeInput: "",
      canUndo: false,
      canRedo: false,
    };

    render(
      <PdfToolkitView
        toolkit={toolkit}
        ocrStatus={null}
        onUpdate={vi.fn()}
        onSwitchToScanner={vi.fn()}
        onNotify={vi.fn()}
      />,
    );

    expect(screen.getByText("IMPORT & INPUT")).toBeInTheDocument();
    expect(screen.getByText("PILIH HALAMAN")).toBeInTheDocument();
    expect(screen.getByText("OPERASI HALAMAN")).toBeInTheDocument();
    expect(screen.getByText("GABUNG & EKSTRAK")).toBeInTheDocument();
    expect(screen.getByText("POTONG PDF (SPLIT)")).toBeInTheDocument();
    expect(screen.getByText("BakwanPDF")).toBeInTheDocument();
  });

  it("ScannerView renders empty state and enhancement controls", () => {
    const scanner: ScannerStateDto = {
      pages: [],
      selected: null,
      showEnhanced: false,
      export: { page_size: "A4", jpeg_quality: 85 },
    };

    render(
      <ScannerView
        scanner={scanner}
        customPresets={[]}
        onPresetsChange={vi.fn()}
        onUpdate={vi.fn()}
        onSentToToolkit={vi.fn()}
        onNotify={vi.fn()}
      />,
    );

    expect(screen.getByText("Pemindai Dokumen")).toBeInTheDocument();
    expect(screen.getByText("Magic Color")).toBeInTheDocument();
    expect(screen.getByText("Ekspor PDF")).toBeInTheDocument();
  });

  it("Optimize, Security, Tools, and Settings views render cleanly", () => {
    const settings: AppSettings = {
      theme: "dark",
      language: "id",
      defaultExportDir: "",
      defaultExportFormat: "pdf",
      scannerDefaultPreset: "MagicColor",
      ocrLang: "eng",
      compressionPreset: "ebook",
      maxConcurrency: 2,
      rememberHistory: true,
    };

    render(
      <>
        <OptimizeView onNotify={vi.fn()} />
        <SecurityView onNotify={vi.fn()} />
        <ToolsView onNotify={vi.fn()} />
        <SettingsView settings={settings} onSettingsChange={vi.fn()} onNotify={vi.fn()} />
      </>,
    );

    expect(screen.getByText("Kompres PDF")).toBeInTheDocument();
    expect(screen.getByText("Enkripsi & Izin PDF")).toBeInTheDocument();
    expect(screen.getByText("Pembaca QR Code")).toBeInTheDocument();
    expect(screen.getByText("Pengaturan Aplikasi")).toBeInTheDocument();
  });

  it("ScannerView supports custom batch scan selection (all, unscanned, manual check)", async () => {
    const mockInvoke = vi.mocked(invoke);
    mockInvoke.mockClear();

    const scanner: ScannerStateDto = {
      pages: [
        {
          id: 101,
          name: "hal1.jpg",
          rawDims: [1000, 1400],
          corners: [
            [0.05, 0.05],
            [0.95, 0.05],
            [0.95, 0.95],
            [0.05, 0.95],
          ],
          rotationDeg: 0,
          params: {
            preset: "MagicColor",
            brightness: 0,
            contrast: 1,
            sharpness: 0.3,
          },
          scanned: true,
          previewDirty: false,
          fileSizeBytes: 12000,
        },
        {
          id: 102,
          name: "hal2.jpg",
          rawDims: [1000, 1400],
          corners: [
            [0.05, 0.05],
            [0.95, 0.05],
            [0.95, 0.95],
            [0.05, 0.95],
          ],
          rotationDeg: 0,
          params: {
            preset: "MagicColor",
            brightness: 0,
            contrast: 1,
            sharpness: 0.3,
          },
          scanned: false,
          previewDirty: false,
          fileSizeBytes: 15000,
        },
      ],
      selected: 0,
      showEnhanced: false,
      export: { page_size: "A4", jpeg_quality: 85 },
    };

    render(
      <ScannerView
        scanner={scanner}
        customPresets={[]}
        onPresetsChange={vi.fn()}
        onUpdate={vi.fn()}
        onSentToToolkit={vi.fn()}
        onNotify={vi.fn()}
      />,
    );

    expect(screen.getByText("Batch Scan (1)")).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("Pilih hal1.jpg untuk batch scan"));
    expect(screen.getByText("Batch Scan (0)")).toBeDisabled();
    expect(screen.getByText("1 dipilih")).toBeInTheDocument();

    fireEvent.click(screen.getByText("Sisipkan ke PDF Toolkit"));
    expect(mockInvoke).toHaveBeenCalledWith("scanner_send_to_toolkit", {
      pageIds: [101],
    });

    fireEvent.click(screen.getByText("Semua"));
    expect(screen.getByText("Batch Scan (1)")).not.toBeDisabled();

    fireEvent.click(screen.getByText("Batch Scan (1)"));
    expect(mockInvoke).toHaveBeenCalledWith("scanner_run_batch_scan", {
      pageIds: [102],
    });
    await flush();
  });

  it("ScannerView Multi Preview displays all pages, filters scanned, and reorders position", async () => {
    const mockInvoke = vi.mocked(invoke);
    mockInvoke.mockClear();

    const scanner: ScannerStateDto = {
      pages: [
        {
          id: 101,
          name: "hal1.jpg",
          rawDims: [1000, 1400],
          corners: [
            [0.05, 0.05],
            [0.95, 0.05],
            [0.95, 0.95],
            [0.05, 0.95],
          ],
          rotationDeg: 0,
          params: {
            preset: "MagicColor",
            brightness: 0,
            contrast: 1,
            sharpness: 0.3,
          },
          scanned: true,
          previewDirty: false,
          fileSizeBytes: 12000,
        },
        {
          id: 102,
          name: "hal2.jpg",
          rawDims: [1000, 1400],
          corners: [
            [0.05, 0.05],
            [0.95, 0.05],
            [0.95, 0.95],
            [0.05, 0.95],
          ],
          rotationDeg: 0,
          params: {
            preset: "MagicColor",
            brightness: 0,
            contrast: 1,
            sharpness: 0.3,
          },
          scanned: false,
          previewDirty: false,
          fileSizeBytes: 15000,
        },
      ],
      selected: 0,
      showEnhanced: false,
      export: { page_size: "A4", jpeg_quality: 85 },
    };

    render(
      <ScannerView
        scanner={scanner}
        customPresets={[]}
        onPresetsChange={vi.fn()}
        onUpdate={vi.fn()}
        onSentToToolkit={vi.fn()}
        onNotify={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByText("Multi Preview"));
    await flush();
    expect(
      screen.getByText("Multi Preview · 2 halaman (1 sudah di-scan)"),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Posisi hal1.jpg"), {
      target: { value: "1" },
    });
    expect(mockInvoke).toHaveBeenCalledWith("scanner_reorder_page", {
      fromIndex: 0,
      toIndex: 1,
    });
    await flush();

    mockInvoke.mockClear();
    const card2 = document.querySelector('[data-multi-card-idx="1"]');
    const origElFromPoint = document.elementFromPoint;
    document.elementFromPoint = vi.fn().mockReturnValue(card2);
    try {
      const handle1 = screen.getByLabelText("Seret untuk ubah urutan hal1.jpg");
      fireEvent.pointerDown(handle1, { button: 0, clientX: 10, clientY: 10 });
      act(() => {
        window.dispatchEvent(
          new MouseEvent("pointermove", { bubbles: true, clientX: 200, clientY: 10 }),
        );
        window.dispatchEvent(
          new MouseEvent("pointerup", { bubbles: true, clientX: 200, clientY: 10 }),
        );
      });
      expect(mockInvoke).toHaveBeenCalledWith("scanner_reorder_page", {
        fromIndex: 0,
        toIndex: 1,
      });
      await flush();
    } finally {
      document.elementFromPoint = origElFromPoint;
    }

    fireEvent.click(screen.getByText("Sudah di-scan (1)"));
    await flush();
    expect(screen.getByLabelText("Posisi hal1.jpg")).toBeInTheDocument();
    expect(screen.queryByLabelText("Posisi hal2.jpg")).not.toBeInTheDocument();
    await flush();
  });

  it("ScannerView refreshes Multi Preview thumbnail after Re-Scan", async () => {
    const mockInvoke = vi.mocked(invoke);
    mockInvoke.mockClear();

    const scanner: ScannerStateDto = {
      pages: [
        {
          id: 201,
          name: "rescan_test.jpg",
          rawDims: [1000, 1400],
          corners: [
            [0.05, 0.05],
            [0.95, 0.05],
            [0.95, 0.95],
            [0.05, 0.95],
          ],
          rotationDeg: 0,
          params: {
            preset: "MagicColor",
            brightness: 0,
            contrast: 1,
            sharpness: 0.3,
          },
          scanned: true,
          previewDirty: false,
          fileSizeBytes: 12000,
        },
      ],
      selected: 0,
      showEnhanced: true,
      export: { page_size: "A4", jpeg_quality: 85 },
    };

    mockInvoke.mockImplementation(async (cmd) => {
      if (cmd === "scanner_run_scan") return scanner;
      if (cmd === "scanner_get_image") return new Uint8Array([0xff, 0xd8, 0xff, 0xd9]).buffer;
      return undefined as never;
    });

    render(
      <ScannerView
        scanner={scanner}
        customPresets={[]}
        onPresetsChange={vi.fn()}
        onUpdate={vi.fn()}
        onSentToToolkit={vi.fn()}
        onNotify={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByText("Multi Preview"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("scanner_get_image", {
        pageId: 201,
        kind: "preview",
      });
    });

    mockInvoke.mockClear();
    fireEvent.click(screen.getByText("Re-Scan"));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("scanner_run_scan", { pageId: 201 });
    });
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("scanner_get_image", {
        pageId: 201,
        kind: "preview",
      });
    });
  });

  it("defaultBakwanFileName formats BakwanPDF_(date_time) with clean extension", () => {
    const dt = new Date(2026, 11, 18, 9, 22, 5);
    expect(defaultBakwanFileName("pdf", dt)).toBe(
      "BakwanPDF_2026-12-18_09-22-05.pdf",
    );
    expect(defaultBakwanFileName(".png", dt)).toBe(
      "BakwanPDF_2026-12-18_09-22-05.png",
    );
  });

  it("SettingsView displays v0.2.1 and rolls back optimistic update on error", async () => {
    const mockInvoke = vi.mocked(invoke);
    mockInvoke.mockRejectedValueOnce(new Error("disk full"));
    const onSettingsChange = vi.fn();
    const onNotify = vi.fn();
    const initial: AppSettings = {
      theme: "dark",
      language: "id",
      defaultExportDir: "",
      defaultExportFormat: "pdf",
      scannerDefaultPreset: "MagicColor",
      ocrLang: "eng",
      compressionPreset: "balanced",
      maxConcurrency: 2,
      rememberHistory: true,
    };

    render(
      <SettingsView
        settings={initial}
        onSettingsChange={onSettingsChange}
        onNotify={onNotify}
      />,
    );

    expect(screen.getByText("BakwanPDF v0.2.1")).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText("Simpan riwayat dokumen & aktivitas lokal"));

    await waitFor(() => {
      expect(onSettingsChange).toHaveBeenNthCalledWith(1, {
        ...initial,
        rememberHistory: false,
      });
      expect(onSettingsChange).toHaveBeenNthCalledWith(2, initial);
      expect(onNotify).toHaveBeenCalledWith(
        expect.stringContaining("disk full"),
        true,
      );
    });
  });

  it("BatchView disables operation select while batch is running", async () => {
    let finish!: (v: unknown[]) => void;
    vi.mocked(invoke).mockImplementation(((cmd: string) =>
      cmd === "batch_run" ? new Promise((r) => { finish = r as (v: unknown[]) => void; }) : Promise.resolve({})) as never);
    vi.mocked(open)
      .mockResolvedValueOnce(["a.pdf"] as never)
      .mockResolvedValueOnce("C:/out" as never);
    render(<BatchView onNotify={vi.fn()} />);
    const select = screen.getByRole("combobox");
    expect(select).not.toBeDisabled();
    fireEvent.click(screen.getByText(/Pilih File/));
    await screen.findByText("Pilih File (1)");
    fireEvent.click(screen.getByText("Folder Output"));
    await screen.findByText(/C:\/out/);
    fireEvent.click(screen.getByText("Jalankan Antrian"));
    await waitFor(() => expect(select).toBeDisabled());
    await act(async () => { finish([]); });
    await waitFor(() => expect(select).not.toBeDisabled());
    vi.mocked(invoke).mockReset().mockResolvedValue({});
  });

  it("WorkspaceView renders empty state safely", async () => {
    const onUnhandled = vi.fn();
    window.addEventListener("unhandledrejection", onUnhandled);
    render(
      <WorkspaceView
        workspace={{ recents: [], history: [], customPresets: [] }}
        onWorkspaceChange={vi.fn()}
        onOpenPdfInToolkit={vi.fn()}
        onOpenPdfInViewer={vi.fn()}
        onNotify={vi.fn()}
      />,
    );
    expect(screen.getByText("Belum ada dokumen di Workspace.")).toBeInTheDocument();
    await flush();
    window.removeEventListener("unhandledrejection", onUnhandled);
    expect(onUnhandled).not.toHaveBeenCalled();
  });

  it("PdfToolkitView Info Dokumen uses target source and +Kosong disables while busy", async () => {
    const mockInvoke = vi.mocked(invoke);
    mockInvoke.mockClear();
    const mkSrc = (id: number) => ({ id, name: `s${id}.pdf`, path: `C:/s${id}.pdf`, pageCount: 1, isImageSource: false, fileSizeBytes: 1 });
    const toolkit: ToolkitStateDto = {
      sources: [mkSrc(1), mkSrc(2)],
      pages: [
        { uid: 1, sourceId: 1, sourcePageIndex: 0, rotationDeg: 0, sourceName: "s1.pdf" },
        { uid: 2, sourceId: 2, sourcePageIndex: 0, rotationDeg: 0, sourceName: "s2.pdf" },
      ],
      selected: [1],
      rangeInput: "",
      canUndo: false,
      canRedo: false,
    };
    let resolveSave!: (v: string | null) => void;
    vi.mocked(save).mockImplementationOnce(() => new Promise((r) => { resolveSave = r as (v: string | null) => void; }) as never);
    render(
      <PdfToolkitView toolkit={toolkit} ocrStatus={null} onUpdate={vi.fn()} onSwitchToScanner={vi.fn()} onNotify={vi.fn()} />,
    );
    mockInvoke.mockResolvedValueOnce({ pageCount: 1, title: null, author: null, pageWidthPt: 595, pageHeightPt: 842 } as never);
    fireEvent.click(screen.getByText("Info Dokumen"));
    expect(mockInvoke).toHaveBeenCalledWith("toolkit_get_metadata", { sourceId: 2 });
    await flush();

    const blank = screen.getByText("+Kosong").closest("button")!;
    fireEvent.click(blank);
    await waitFor(() => expect(blank).toBeDisabled());
    await act(async () => { resolveSave(null); });
    await waitFor(() => expect(blank).not.toBeDisabled());
  });

  it("AnnotateView adds annotation and selects it without state-updater warnings", async () => {
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    URL.createObjectURL = vi.fn(() => "blob:test");
    URL.revokeObjectURL = vi.fn();
    vi.mocked(invoke).mockImplementation((async (cmd: string) =>
      cmd === "toolkit_render_page" ? new Uint8Array([1, 2, 3]).buffer : {}) as never);
    const toolkit: ToolkitStateDto = {
      sources: [{ id: 1, name: "a.pdf", path: "C:/a.pdf", pageCount: 2, isImageSource: false, fileSizeBytes: 1 }],
      pages: [],
      selected: [],
      rangeInput: "",
      canUndo: false,
      canRedo: false,
    };
    try {
      render(<AnnotateView toolkit={toolkit} onImportPdf={vi.fn()} onNotify={vi.fn()} />);
      const img = await screen.findByAltText("Halaman Anotasi");
      const overlay = img.parentElement as HTMLElement;
      overlay.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 100, right: 100, bottom: 100, x: 0, y: 0, toJSON: () => ({}) });
      fireEvent.click(overlay, { clientX: 10, clientY: 10 });
      fireEvent.click(overlay, { clientX: 20, clientY: 20 });
      const rows = screen.getAllByText(/^#\d+ highlight/);
      expect(rows).toHaveLength(2);
      expect(rows[1].parentElement?.className).toContain("border-[var(--accent-amber)]");
      expect(rows[0].parentElement?.className).not.toContain("border-[var(--accent-amber)]");
      await flush();
      expect(errSpy).not.toHaveBeenCalled();
    } finally {
      errSpy.mockRestore();
      vi.mocked(invoke).mockReset().mockResolvedValue({});
    }
  });

  it("useKeyboardShortcuts dispatches handlers and OcrDrawer renders without crashing", async () => {
    const onUndo = vi.fn();
    const onEscape = vi.fn();
    function Harness() {
      useKeyboardShortcuts({ onUndo, onEscape });
      return <input aria-label="field" />;
    }
    const { unmount } = render(<Harness />);
    fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(onUndo).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(screen.getByLabelText("field"), { key: "z", ctrlKey: true });
    expect(onUndo).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onEscape).toHaveBeenCalledTimes(1);
    unmount();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onEscape).toHaveBeenCalledTimes(1);

    const { container } = render(
      <OcrDrawer page={null} pageNumber={1} ocrStatus={null} onClose={vi.fn()} onNotify={vi.fn()} />,
    );
    expect(container).toBeDefined();
    await flush();
  });
});