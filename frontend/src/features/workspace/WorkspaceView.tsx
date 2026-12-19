import { useMemo, useState } from "react";
import {
  CopyCheck,
  Edit3,
  FileText,
  FolderOpen,
  Grid,
  History,
  List,
  Search,
  Star,
  Tag,
  Trash2,
} from "lucide-react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { tauriApi } from "../../services/tauriApi";
import { defaultBakwanFileName } from "../../utils/filename";
import type { DuplicateGroup, WorkspaceData } from "../../types/bakwan";

interface WorkspaceViewProps {
  workspace: WorkspaceData;
  onWorkspaceChange: (next: WorkspaceData) => void;
  onOpenPdfInToolkit: (path: string) => void;
  onOpenPdfInViewer: (path: string) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function WorkspaceView({
  workspace,
  onWorkspaceChange,
  onOpenPdfInToolkit,
  onOpenPdfInViewer,
  onNotify,
}: WorkspaceViewProps) {
  const [query, setQuery] = useState("");
  const [onlyFav, setOnlyFav] = useState(false);
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  const [tab, setTab] = useState<"recents" | "history" | "duplicates">("recents");
  const [duplicates, setDuplicates] = useState<DuplicateGroup[]>([]);
  const [editingTagsPath, setEditingTagsPath] = useState<string | null>(null);
  const [tagsInput, setTagsInput] = useState("");
  const [catInput, setCatInput] = useState("Document");
  const [confirmDeletePath, setConfirmDeletePath] = useState<string | null>(null);
  const [metaEditPath, setMetaEditPath] = useState<string | null>(null);
  const [metaTitle, setMetaTitle] = useState("");
  const [metaAuthor, setMetaAuthor] = useState("");

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return workspace.recents.filter((r) => {
      if (onlyFav && !r.favorite) return false;
      if (!q) return true;
      return (
        r.name.toLowerCase().includes(q) ||
        r.category.toLowerCase().includes(q) ||
        r.tags.some((tg) => tg.toLowerCase().includes(q))
      );
    });
  }, [workspace.recents, query, onlyFav]);

  const handleAddFile = async () => {
    const picked = await open({
      multiple: true,
      filters: [{ name: "Documents", extensions: ["pdf", "jpg", "jpeg", "png", "webp"] }],
    });
    if (!picked) return;
    const paths = Array.isArray(picked) ? picked : [picked];
    try {
      let latest = workspace;
      for (const p of paths) {
        latest = await tauriApi.workspaceAddRecent(p);
      }
      onWorkspaceChange(latest);
      onNotify(`Menambahkan ${paths.length} dokumen ke Workspace`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleCheckDuplicates = async () => {
    setTab("duplicates");
    try {
      const paths = workspace.recents.map((r) => r.path);
      const groups = await tauriApi.workspaceFindDuplicates(paths);
      setDuplicates(groups);
      onNotify(groups.length > 0 ? `Ditemukan ${groups.length} grup duplikat` : "Tidak ada duplikat");
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleRename = async (oldPath: string) => {
    const nextPath = await save({ defaultPath: oldPath });
    if (!nextPath || nextPath === oldPath) return;
    try {
      const next = await tauriApi.workspaceRenameFile(oldPath, nextPath);
      onWorkspaceChange(next);
      onNotify("File berhasil diganti nama");
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  const handleSaveMeta = async () => {
    if (!metaEditPath) return;
    const outPath = await save({
      defaultPath: defaultBakwanFileName("pdf"),
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (!outPath) return;
    try {
      await tauriApi.toolkitUpdateMetadata(metaEditPath, outPath, metaTitle, metaAuthor);
      setMetaEditPath(null);
      onNotify(`Metadata disimpan ke ${outPath}`);
    } catch (err) {
      onNotify(String(err), true);
    }
  };

  return (
    <div className="flex flex-1 flex-col overflow-hidden bg-[var(--bg-canvas)] p-4">
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={handleAddFile}
          className="flex items-center gap-1.5 rounded-md bg-[var(--accent-amber)] px-3 py-1.5 text-xs font-semibold text-[var(--accent-text)]"
        >
          <FolderOpen className="h-3.5 w-3.5" />
          Buka Dokumen
        </button>

        <div className="flex rounded-md border border-[var(--border-passive)] bg-[var(--bg-panel)] p-0.5 text-xs">
          <button
            type="button"
            onClick={() => setTab("recents")}
            className={`rounded px-2.5 py-1 ${tab === "recents" ? "bg-[var(--accent-amber)] text-[var(--accent-text)] font-semibold" : "text-[var(--text-secondary)]"}`}
          >
            Dokumen ({workspace.recents.length})
          </button>
          <button
            type="button"
            onClick={() => setTab("history")}
            className={`flex items-center gap-1 rounded px-2.5 py-1 ${tab === "history" ? "bg-[var(--accent-amber)] text-[var(--accent-text)] font-semibold" : "text-[var(--text-secondary)]"}`}
          >
            <History className="h-3 w-3" />
            Riwayat ({workspace.history.length})
          </button>
          <button
            type="button"
            onClick={handleCheckDuplicates}
            className={`flex items-center gap-1 rounded px-2.5 py-1 ${tab === "duplicates" ? "bg-[var(--accent-amber)] text-[var(--accent-text)] font-semibold" : "text-[var(--text-secondary)]"}`}
          >
            <CopyCheck className="h-3 w-3" />
            Duplikat
          </button>
        </div>

        <div className="relative ml-auto flex items-center gap-2">
          <Search className="pointer-events-none absolute left-2.5 h-3.5 w-3.5 text-[var(--text-secondary)]" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Cari nama, tag, kategori..."
            className="w-56 rounded-md border border-[var(--border-passive)] bg-[var(--bg-panel)] py-1.5 pl-8 pr-2 text-xs text-[var(--text-primary)]"
          />
          <button
            type="button"
            onClick={() => setOnlyFav((v) => !v)}
            className={`flex items-center gap-1 rounded-md border px-2.5 py-1.5 text-xs ${
              onlyFav
                ? "border-[var(--accent-amber)] bg-[var(--bg-elevated)] text-[var(--accent-amber)]"
                : "border-[var(--border-passive)] bg-[var(--bg-panel)] text-[var(--text-secondary)]"
            }`}
          >
            <Star className="h-3.5 w-3.5" />
            Favorit
          </button>
          <button
            type="button"
            onClick={() => setViewMode(viewMode === "grid" ? "list" : "grid")}
            aria-label="Ganti tampilan Grid atau List"
            className="rounded-md border border-[var(--border-passive)] bg-[var(--bg-panel)] p-1.5 text-[var(--text-secondary)]"
          >
            {viewMode === "grid" ? <List className="h-3.5 w-3.5" /> : <Grid className="h-3.5 w-3.5" />}
          </button>
        </div>
      </div>

      {tab === "recents" && (
        <div className="flex-1 overflow-y-auto">
          {filtered.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center gap-2 text-xs text-[var(--text-secondary)]">
              <FileText className="h-10 w-10 opacity-40" />
              <p>Belum ada dokumen di Workspace.</p>
            </div>
          ) : (
            <div
              className={
                viewMode === "grid"
                  ? "grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4"
                  : "flex flex-col gap-2"
              }
            >
              {filtered.map((doc) => (
                <div
                  key={doc.path}
                  className="flex flex-col justify-between gap-2 rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3 text-xs"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <p className="truncate font-semibold text-[var(--text-primary)]">{doc.name}</p>
                      <p className="truncate text-[11px] text-[var(--text-secondary)]">
                        {doc.pageCount} hal · {(doc.sizeBytes / 1024).toFixed(1)} KB · {doc.category}
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-label="Toggle favorit"
                      onClick={() =>
                        tauriApi
                          .workspaceToggleFavorite(doc.path)
                          .then(onWorkspaceChange)
                          .catch((e) => onNotify(String(e), true))
                      }
                      className={doc.favorite ? "text-[var(--accent-amber)]" : "text-[var(--text-secondary)]"}
                    >
                      <Star className="h-4 w-4" fill={doc.favorite ? "currentColor" : "none"} />
                    </button>
                  </div>

                  {doc.tags.length > 0 && (
                    <div className="flex flex-wrap gap-1">
                      {doc.tags.map((tg) => (
                        <span
                          key={tg}
                          className="rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] text-[var(--text-secondary)]"
                        >
                          #{tg}
                        </span>
                      ))}
                    </div>
                  )}

                  <div className="flex flex-wrap items-center gap-1 pt-1">
                    {doc.path.toLowerCase().endsWith(".pdf") && (
                      <>
                        <button
                          type="button"
                          onClick={() => onOpenPdfInViewer(doc.path)}
                          className="rounded bg-[var(--accent-amber)] px-2 py-1 text-[11px] font-semibold text-[var(--accent-text)]"
                        >
                          Baca
                        </button>
                        <button
                          type="button"
                          onClick={() => onOpenPdfInToolkit(doc.path)}
                          className="rounded border border-[var(--border-passive)] bg-[var(--bg-elevated)] px-2 py-1 text-[11px]"
                        >
                          Toolkit
                        </button>
                        <button
                          type="button"
                          title="Edit Metadata"
                          onClick={() => {
                            setMetaEditPath(doc.path);
                            setMetaTitle("");
                            setMetaAuthor("");
                          }}
                          className="rounded border border-[var(--border-passive)] p-1 text-[var(--text-secondary)]"
                        >
                          <Edit3 className="h-3 w-3" />
                        </button>
                      </>
                    )}
                    <button
                      type="button"
                      title="Tag & Kategori"
                      onClick={() => {
                        setEditingTagsPath(doc.path);
                        setTagsInput(doc.tags.join(", "));
                        setCatInput(doc.category);
                      }}
                      className="rounded border border-[var(--border-passive)] p-1 text-[var(--text-secondary)]"
                    >
                      <Tag className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      onClick={() => handleRename(doc.path)}
                      className="rounded border border-[var(--border-passive)] px-1.5 py-1 text-[11px] text-[var(--text-secondary)]"
                    >
                      Rename
                    </button>
                    <button
                      type="button"
                      title="Hapus"
                      onClick={() => setConfirmDeletePath(doc.path)}
                      className="ml-auto rounded p-1 text-[var(--danger-text)] hover:bg-[var(--danger-bg)]"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {tab === "history" && (
        <div className="flex-1 overflow-y-auto">
          <div className="mb-2 flex justify-end">
            <button
              type="button"
              onClick={() =>
                tauriApi
                  .workspaceClearHistory()
                  .then(onWorkspaceChange)
                  .catch((e) => onNotify(String(e), true))
              }
              className="rounded border border-[var(--danger-border)] bg-[var(--danger-bg)] px-2.5 py-1 text-xs text-[var(--danger-text)]"
            >
              Bersihkan Riwayat
            </button>
          </div>
          <div className="flex flex-col gap-1.5">
            {workspace.history.map((h) => (
              <div
                key={h.id}
                className="flex items-center justify-between rounded border border-[var(--border-passive)] bg-[var(--bg-panel)] px-3 py-2 text-xs"
              >
                <div>
                  <span className="font-semibold text-[var(--text-primary)]">{h.label}</span>
                  <span className="ml-2 text-[var(--text-secondary)]">{h.detail ?? ""}</span>
                </div>
                <span className="text-[11px] text-[var(--accent-amber)]">{h.status}</span>
              </div>
            ))}
          </div>
        </div>
      )}

      {tab === "duplicates" && (
        <div className="flex-1 overflow-y-auto">
          {duplicates.length === 0 ? (
            <p className="text-xs text-[var(--text-secondary)]">Tidak ditemukan file duplikat berdasarkan SHA-256.</p>
          ) : (
            <div className="flex flex-col gap-2">
              {duplicates.map((g) => (
                <div
                  key={g.sha256}
                  className="rounded border border-[var(--border-passive)] bg-[var(--bg-panel)] p-3 text-xs"
                >
                  <p className="font-semibold text-[var(--accent-amber)]">
                    Duplikat ({(g.sizeBytes / 1024).toFixed(1)} KB) · {g.sha256.slice(0, 12)}
                  </p>
                  <ul className="mt-1 list-disc pl-4 text-[var(--text-secondary)]">
                    {g.paths.map((p) => (
                      <li key={p}>{p}</li>
                    ))}
                  </ul>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {editingTagsPath && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-sm rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="mb-2 text-sm font-semibold">Edit Tag & Kategori</h3>
            <label className="mb-2 flex flex-col gap-1">
              <span>Kategori</span>
              <input
                value={catInput}
                onChange={(e) => setCatInput(e.target.value)}
                className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
              />
            </label>
            <label className="mb-3 flex flex-col gap-1">
              <span>Tag (pisahkan koma)</span>
              <input
                value={tagsInput}
                onChange={(e) => setTagsInput(e.target.value)}
                className="rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
              />
            </label>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setEditingTagsPath(null)} className="rounded border border-[var(--border-passive)] px-3 py-1">
                Batal
              </button>
              <button
                type="button"
                onClick={() => {
                  const tags = tagsInput.split(",").map((s) => s.trim()).filter(Boolean);
                  tauriApi
                    .workspaceSetTags(editingTagsPath, tags, catInput)
                    .then((next) => {
                      onWorkspaceChange(next);
                      setEditingTagsPath(null);
                    })
                    .catch((e) => onNotify(String(e), true));
                }}
                className="rounded bg-[var(--accent-amber)] px-3 py-1 font-semibold text-[var(--accent-text)]"
              >
                Simpan
              </button>
            </div>
          </div>
        </div>
      )}

      {confirmDeletePath && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-sm rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="mb-2 text-sm font-semibold text-[var(--danger-text)]">Hapus File Permanen?</h3>
            <p className="mb-4 break-all text-[var(--text-secondary)]">{confirmDeletePath}</p>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setConfirmDeletePath(null)} className="rounded border border-[var(--border-passive)] px-3 py-1">
                Batal
              </button>
              <button
                type="button"
                onClick={() => {
                  tauriApi
                    .workspaceDeleteFile(confirmDeletePath, true)
                    .then((next) => {
                      onWorkspaceChange(next);
                      setConfirmDeletePath(null);
                      onNotify("File dihapus");
                    })
                    .catch((e) => onNotify(String(e), true));
                }}
                className="rounded bg-[var(--danger-bg)] px-3 py-1 font-semibold text-[var(--danger-text)] border border-[var(--danger-border)]"
              >
                Hapus
              </button>
            </div>
          </div>
        </div>
      )}

      {metaEditPath && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-sm rounded-lg border border-[var(--border-passive)] bg-[var(--bg-panel)] p-4 text-xs">
            <h3 className="mb-2 text-sm font-semibold">Edit Metadata PDF</h3>
            <input
              placeholder="Judul Dokumen"
              value={metaTitle}
              onChange={(e) => setMetaTitle(e.target.value)}
              className="mb-2 w-full rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
            />
            <input
              placeholder="Penulis"
              value={metaAuthor}
              onChange={(e) => setMetaAuthor(e.target.value)}
              className="mb-3 w-full rounded border border-[var(--border-passive)] bg-[var(--bg-canvas)] px-2 py-1"
            />
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setMetaEditPath(null)} className="rounded border border-[var(--border-passive)] px-3 py-1">
                Batal
              </button>
              <button
                type="button"
                onClick={handleSaveMeta}
                className="rounded bg-[var(--accent-amber)] px-3 py-1 font-semibold text-[var(--accent-text)]"
              >
                Simpan PDF Baru
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
