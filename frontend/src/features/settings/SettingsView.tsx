import { open } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import type { AppSettings } from "../../types/bakwan";

interface SettingsViewProps {
  settings: AppSettings;
  onSettingsChange: (next: AppSettings) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function SettingsView({
  settings,
  onSettingsChange,
  onNotify,
}: SettingsViewProps) {
  const saveSettings = (patch: Partial<AppSettings>) => {
    const prev = settings;
    const next = { ...settings, ...patch };
    onSettingsChange(next);
    tauriApi
      .settingsUpdate(next)
      .then((saved) => {
        onSettingsChange(saved);
        onNotify("Pengaturan disimpan");
      })
      .catch((e) => {
        onSettingsChange(prev);
        onNotify(String(e), true);
      });
  };

  return (
    <div className="flex flex-1 flex-col gap-4 overflow-y-auto bg-[var(--bg-canvas)] p-6 text-xs">
      <div className="grid max-w-2xl gap-4 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-5">
        <h2 className="text-base font-semibold">Pengaturan Aplikasi</h2>

        <div className="grid grid-cols-2 gap-3">
          <label className="flex flex-col gap-1">
            <span>Tema Tampilan</span>
            <select
              value={settings.theme}
              onChange={(e) => saveSettings({ theme: e.target.value as AppSettings["theme"] })}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
            >
              <option value="dark">Dark</option>
              <option value="light">Light</option>
              <option value="system">Ikuti Sistem</option>
            </select>
          </label>

          <label className="flex flex-col gap-1">
            <span>Bahasa / Language</span>
            <select
              value={settings.language}
              onChange={(e) => saveSettings({ language: e.target.value as AppSettings["language"] })}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
            >
              <option value="id">Indonesia</option>
              <option value="en">English</option>
            </select>
          </label>

          <label className="flex flex-col gap-1">
            <span>Bahasa Default OCR</span>
            <input
              value={settings.ocrLang}
              onChange={(e) => saveSettings({ ocrLang: e.target.value })}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
            />
          </label>

          <label className="flex flex-col gap-1">
            <span>Konkurensi Batch</span>
            <input
              type="number"
              min={1}
              max={8}
              value={settings.maxConcurrency}
              onChange={(e) => saveSettings({ maxConcurrency: Number(e.target.value) || 2 })}
              className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
            />
          </label>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={async () => {
              const dir = await open({ directory: true });
              if (typeof dir === "string") saveSettings({ defaultExportDir: dir });
            }}
            className="rounded bg-[var(--bg-elevated)] px-3 py-1.5"
          >
            Folder Ekspor Default
          </button>
          <span className="truncate text-[var(--text-secondary)]">
            {settings.defaultExportDir || "Default (Ask on save)"}
          </span>
        </div>

        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={settings.rememberHistory}
            onChange={(e) => saveSettings({ rememberHistory: e.target.checked })}
          />
          Simpan riwayat dokumen & aktivitas lokal
        </label>

        <div className="border-t border-[var(--border-passive)] pt-3">
          <h3 className="mb-2 font-semibold">Pintasan Keyboard</h3>
          <div className="grid grid-cols-2 gap-1 text-[var(--text-secondary)]">
            <span>Ctrl+Z / Ctrl+Y</span><span>Undo / Redo Toolkit</span>
            <span>Ctrl+A</span><span>Pilih Semua Halaman</span>
            <span>Delete</span><span>Hapus Halaman Terpilih</span>
            <span>Escape</span><span>Batalkan Pilihan / Tutup Drawer</span>
          </div>
        </div>

        <div className="border-t border-[var(--border-passive)] pt-3 text-[var(--text-secondary)]">
          <p className="font-semibold text-[var(--text-primary)]">BakwanPDF v0.2.1</p>
          <p>Desktop PDF Suite · Rust + PDFium + Tauri 2 + React</p>
        </div>
      </div>
    </div>
  );
}
