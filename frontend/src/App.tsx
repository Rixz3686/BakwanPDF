import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { NavRail } from "./components/NavRail";
import { StatusBar } from "./components/StatusBar";
import { TopBar } from "./components/TopBar";
import { AnnotateView } from "./features/annotate/AnnotateView";
import { BatchView } from "./features/batch/BatchView";
import { OptimizeView } from "./features/optimize/OptimizeView";
import { PdfToolkitView } from "./features/pdf-tools/PdfToolkitView";
import { ScannerView } from "./features/scanner/ScannerView";
import { SecurityView } from "./features/security/SecurityView";
import { SettingsView } from "./features/settings/SettingsView";
import { ToolsView } from "./features/tools/ToolsView";
import { PdfViewerView } from "./features/viewer/PdfViewerView";
import { WorkspaceView } from "./features/workspace/WorkspaceView";
import { useKeyboardShortcuts } from "./hooks/useKeyboardShortcuts";
import { tauriApi } from "./services/tauriApi";
import type {
  AppMode,
  AppSettings,
  EngineStatusDto,
  JobProgress,
  ScannerStateDto,
  ToolkitStateDto,
  WorkspaceData,
} from "./types/bakwan";

const EMPTY_SCANNER: ScannerStateDto = {
  pages: [],
  selected: null,
  showEnhanced: false,
  export: { page_size: "A4", jpeg_quality: 85 },
};

const EMPTY_TOOLKIT: ToolkitStateDto = {
  sources: [],
  pages: [],
  selected: [],
  rangeInput: "",
  canUndo: false,
  canRedo: false,
};

const DEFAULT_SETTINGS: AppSettings = {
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

const EMPTY_WORKSPACE: WorkspaceData = {
  recents: [],
  history: [],
  customPresets: [],
};

export function App() {
  const [mode, setMode] = useState<AppMode>("Scanner");
  const [scanner, setScanner] = useState<ScannerStateDto>(EMPTY_SCANNER);
  const [toolkit, setToolkit] = useState<ToolkitStateDto>(EMPTY_TOOLKIT);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [workspace, setWorkspace] = useState<WorkspaceData>(EMPTY_WORKSPACE);
  const [engineStatus, setEngineStatus] = useState<EngineStatusDto | null>(null);
  const [statusMessage, setStatusMessage] = useState("Siap");
  const [statusIsError, setStatusIsError] = useState(false);
  const [jobProgress, setJobProgress] = useState<JobProgress | null>(null);
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const [viewResetTick, setViewResetTick] = useState(0);

  const notify = useCallback((msg: string, isError = false) => {
    setStatusMessage(msg);
    setStatusIsError(isError);
  }, []);

  useEffect(() => {
    const resolved =
      settings.theme === "system"
        ? typeof window.matchMedia === "function" &&
          window.matchMedia("(prefers-color-scheme: light)").matches
          ? "light"
          : "dark"
        : settings.theme;
    document.documentElement.setAttribute("data-theme", resolved);
  }, [settings.theme]);

  useEffect(() => {
    Promise.all([
      tauriApi.getEngineStatus(),
      tauriApi.scannerGetState(),
      tauriApi.toolkitGetState(),
      tauriApi.settingsGet().catch(() => DEFAULT_SETTINGS),
      tauriApi.workspaceGetState().catch(() => EMPTY_WORKSPACE),
      tauriApi.getStartupFiles().catch(() => [] as string[]),
    ])
      .then(([eng, scn, tk, cfg, ws, startup]) => {
        setEngineStatus(eng);
        setScanner(scn);
        setToolkit(tk);
        setSettings(cfg);
        setWorkspace(ws);

        if (startup.length > 0) {
          const pdfs = startup.filter((p) => p.toLowerCase().endsWith(".pdf"));
          const imgs = startup.filter((p) => /\.(jpg|jpeg|png|webp)$/i.test(p));
          if (pdfs.length > 0) {
            setMode("PdfToolkit");
            tauriApi.toolkitImportPdfs(pdfs).then(setToolkit).catch(() => {});
          } else if (imgs.length > 0) {
            setMode("Scanner");
            tauriApi.scannerImportImages(imgs).then(setScanner).catch(() => {});
          }
        }
      })
      .catch((err) => notify(String(err), true));

    let disposed = false;
    let progressTimer: ReturnType<typeof setTimeout> | null = null;
    let unlistenProgress: (() => void) | undefined;
    let unlistenDrop: (() => void) | undefined;

    listen<JobProgress>("bakwan://job-progress", (e) => {
      if (disposed) return;
      if (progressTimer) {
        clearTimeout(progressTimer);
        progressTimer = null;
      }
      setJobProgress(e.payload);
      if (e.payload.current >= e.payload.total) {
        progressTimer = setTimeout(() => {
          if (!disposed) setJobProgress(null);
        }, 1200);
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlistenProgress = fn;
    }).catch(() => {});

    try {
      getCurrentWebview()
        .onDragDropEvent((event) => {
          if (disposed) return;
          if (event.payload.type === "enter" || event.payload.type === "over") {
            setIsDraggingOver(true);
            return;
          }
          if (event.payload.type === "leave") {
            setIsDraggingOver(false);
            return;
          }
          if (event.payload.type !== "drop") return;
          setIsDraggingOver(false);
          const paths = event.payload.paths;
          const pdfs = paths.filter((p) => p.toLowerCase().endsWith(".pdf"));
          const imgs = paths.filter((p) => /\.(jpg|jpeg|png|webp)$/i.test(p));
          if (pdfs.length > 0 && imgs.length > 0) {
            setMode("PdfToolkit");
            Promise.all([
              tauriApi.toolkitImportPdfs(pdfs),
              tauriApi.scannerImportImages(imgs),
            ])
              .then(([nextTk, nextScn]) => {
                setToolkit(nextTk);
                setScanner(nextScn);
                notify(`Mengimpor ${pdfs.length} PDF & ${imgs.length} gambar`);
              })
              .catch((err) => notify(String(err), true));
          } else if (pdfs.length > 0) {
            setMode("PdfToolkit");
            tauriApi
              .toolkitImportPdfs(pdfs)
              .then((next) => {
                setToolkit(next);
                notify(`Berhasil mengimpor ${pdfs.length} PDF`);
                for (const p of pdfs) {
                  tauriApi.workspaceAddRecent(p).then(setWorkspace).catch(() => {});
                }
              })
              .catch((err) => notify(String(err), true));
          } else if (imgs.length > 0) {
            setMode("Scanner");
            tauriApi
              .scannerImportImages(imgs)
              .then((next) => {
                setScanner(next);
                notify(`Berhasil mengimpor ${imgs.length} gambar`);
              })
              .catch((err) => notify(String(err), true));
          }
        })
        .then((fn) => {
          if (disposed) fn();
          else unlistenDrop = fn;
        })
        .catch(() => {});
    } catch {
      // Non-Tauri test environment
    }

    return () => {
      disposed = true;
      if (progressTimer) clearTimeout(progressTimer);
      unlistenProgress?.();
      unlistenDrop?.();
    };
  }, [notify]);

  useKeyboardShortcuts({
    onUndo: () => {
      if (mode === "PdfToolkit" && toolkit.canUndo) {
        tauriApi.toolkitUndo().then(setToolkit).catch((e) => notify(String(e), true));
      }
    },
    onRedo: () => {
      if (mode === "PdfToolkit" && toolkit.canRedo) {
        tauriApi.toolkitRedo().then(setToolkit).catch((e) => notify(String(e), true));
      }
    },
    onSelectAll: () => {
      if (mode === "PdfToolkit" && toolkit.pages.length > 0) {
        tauriApi
          .toolkitSelectPreset("all")
          .then(setToolkit)
          .catch((e) => notify(String(e), true));
      }
    },
    onDelete: () => {
      if (mode === "PdfToolkit" && toolkit.selected.length > 0) {
        tauriApi
          .toolkitDeleteSelected()
          .then(setToolkit)
          .catch((e) => notify(String(e), true));
      }
    },
    onEscape: () => {
      if (mode === "PdfToolkit" && toolkit.selected.length > 0) {
        tauriApi
          .toolkitSelectPreset("none")
          .then(setToolkit)
          .catch((e) => notify(String(e), true));
      }
    },
  });

  const openPdfsAndSwitch = (paths: string[], targetMode: AppMode) => {
    tauriApi
      .toolkitImportPdfs(paths)
      .then((next) => {
        setToolkit(next);
        setMode(targetMode);
        for (const p of paths) {
          tauriApi.workspaceAddRecent(p).then(setWorkspace).catch(() => {});
        }
      })
      .catch((e) => notify(String(e), true));
  };

  const latestSource =
    toolkit.sources.length > 0
      ? toolkit.sources[toolkit.sources.length - 1]
      : null;
  const activeDocLabel =
    mode === "Scanner"
      ? scanner.pages.length > 0
        ? `${scanner.pages.length} gambar scan`
        : "Belum ada gambar"
      : latestSource
        ? toolkit.sources.length > 1
          ? `${latestSource.name} (+${toolkit.sources.length - 1}) · ${toolkit.pages.length} halaman`
          : `${latestSource.name} · ${toolkit.pages.length} halaman`
        : "Belum ada file PDF";

  const leftSummary =
    mode === "Scanner"
      ? `${scanner.pages.length} halaman di scanner`
      : `${toolkit.pages.length} halaman (${toolkit.selected.length} dipilih)`;

  const canClear =
    mode === "Scanner"
      ? scanner.pages.length > 0
      : mode === "Viewer" || mode === "PdfToolkit" || mode === "Annotate"
        ? toolkit.pages.length > 0 || toolkit.sources.length > 0
        : mode === "Workspace"
          ? workspace.recents.length > 0 || workspace.history.length > 0
          : true;

  const handleClearWorkspace = () => {
    if (mode === "Scanner") {
      tauriApi
        .scannerClear()
        .then((next) => {
          setScanner(next);
          notify("Workspace Scanner dikosongkan");
        })
        .catch((e) => notify(String(e), true));
      return;
    }
    if (mode === "Viewer" || mode === "PdfToolkit" || mode === "Annotate") {
      tauriApi
        .toolkitClear()
        .then((next) => {
          setToolkit(next);
          setViewResetTick((t) => t + 1);
          notify("Workspace PDF dikosongkan");
        })
        .catch((e) => notify(String(e), true));
      return;
    }
    if (mode === "Workspace") {
      tauriApi
        .workspaceClearHistory()
        .then((next) => {
          setWorkspace(next);
          notify("Riwayat workspace dikosongkan");
        })
        .catch((e) => notify(String(e), true));
      return;
    }
    setViewResetTick((t) => t + 1);
    notify(`Workspace ${mode} dikosongkan`);
  };

  return (
    <div className="relative flex h-screen w-screen flex-col overflow-hidden bg-[var(--bg-app)]">
      {isDraggingOver && (
        <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center border-2 border-dashed border-[var(--accent-amber)] bg-black/50 backdrop-blur-[1px]">
          <span className="rounded-lg bg-[var(--bg-panel)] px-5 py-3 text-sm font-semibold text-[var(--accent-amber)] shadow-lg">
            Lepaskan file PDF atau gambar di sini
          </span>
        </div>
      )}

      <TopBar
        mode={mode}
        activeDocLabel={activeDocLabel}
        canUndo={toolkit.canUndo}
        canRedo={toolkit.canRedo}
        onUndo={() =>
          tauriApi.toolkitUndo().then(setToolkit).catch((e) => notify(String(e), true))
        }
        onRedo={() =>
          tauriApi.toolkitRedo().then(setToolkit).catch((e) => notify(String(e), true))
        }
        canClear={canClear}
        onClearWorkspace={handleClearWorkspace}
      />

      <div className="flex flex-1 overflow-hidden">
        <NavRail mode={mode} lang={settings.language} onModeChange={setMode} />

        {mode === "Workspace" && (
          <WorkspaceView
            workspace={workspace}
            onWorkspaceChange={setWorkspace}
            onOpenPdfInToolkit={(p) => openPdfsAndSwitch([p], "PdfToolkit")}
            onOpenPdfInViewer={(p) => openPdfsAndSwitch([p], "Viewer")}
            onNotify={notify}
          />
        )}
        {mode === "Viewer" && (
          <PdfViewerView
            toolkit={toolkit}
            onImportPdf={(paths) => openPdfsAndSwitch(paths, "Viewer")}
            onNotify={notify}
          />
        )}
        {mode === "Scanner" && (
          <ScannerView
            scanner={scanner}
            customPresets={workspace.customPresets}
            onPresetsChange={(customPresets) => setWorkspace((ws) => ({ ...ws, customPresets }))}
            onUpdate={setScanner}
            onSentToToolkit={(count) => {
              tauriApi.toolkitGetState().then(setToolkit).catch(() => {});
              setMode("PdfToolkit");
              notify(`Menyisipkan ${count} halaman scan ke PDF Toolkit`);
            }}
            onNotify={notify}
          />
        )}
        {mode === "PdfToolkit" && (
          <PdfToolkitView
            toolkit={toolkit}
            ocrStatus={engineStatus?.ocr ?? null}
            ocrLang={settings.ocrLang}
            onUpdate={setToolkit}
            onSwitchToScanner={() => setMode("Scanner")}
            onNotify={notify}
          />
        )}
        {mode === "Annotate" && (
          <AnnotateView
            key={`annotate-${viewResetTick}`}
            toolkit={toolkit}
            onImportPdf={(paths) => openPdfsAndSwitch(paths, "Annotate")}
            onNotify={notify}
          />
        )}
        {mode === "Optimize" && <OptimizeView key={`opt-${viewResetTick}`} onNotify={notify} />}
        {mode === "Security" && <SecurityView key={`sec-${viewResetTick}`} onNotify={notify} />}
        {mode === "Batch" && <BatchView key={`batch-${viewResetTick}`} onNotify={notify} />}
        {mode === "Tools" && <ToolsView key={`tools-${viewResetTick}`} onNotify={notify} />}
        {mode === "Settings" && (
          <SettingsView
            settings={settings}
            onSettingsChange={setSettings}
            onNotify={notify}
          />
        )}
      </div>

      <StatusBar
        leftSummary={leftSummary}
        statusMessage={statusMessage}
        statusIsError={statusIsError}
        engineStatus={engineStatus}
        jobProgress={jobProgress}
        onCancelJob={(id) => {
          tauriApi
            .cancelJob(id)
            .then((cancelled) => {
              if (!cancelled) setJobProgress(null);
            })
            .catch(() => setJobProgress(null));
        }}
      />
    </div>
  );
}

export default App;
