import { invoke } from "@tauri-apps/api/core";
import type {
  AnnotationItem,
  AppSettings,
  BatchItemResult,
  BatchTaskInput,
  CompressOptions,
  CompressReport,
  CustomFilterPreset,
  DocumentClassification,
  DuplicateGroup,
  EnhanceParams,
  EngineStatusDto,
  ExportConfig,
  HeaderFooterConfig,
  ImageExportFormat,
  OcrDetailedDto,
  OcrEngineStatus,
  OcrPageResultDto,
  PageNumberConfig,
  PdfCompareResult,
  PdfMetadataDto,
  PdfSecurityInfo,
  RedactionRect,
  ScannerStateDto,
  SplitModePayload,
  ToolkitStateDto,
  ViewerSearchMatch,
  WatermarkConfig,
  WorkspaceData,
} from "../types/bakwan";

function toImageBlobUrl(raw: ArrayBuffer | number[]): string {
  const bytes =
    raw instanceof ArrayBuffer ? new Uint8Array(raw) : new Uint8Array(raw);
  const mime =
    bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xd8
      ? "image/jpeg"
      : "image/png";
  const blob = new Blob([bytes], { type: mime });
  return URL.createObjectURL(blob);
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function bakwanProtocolUrl(path: string): string {
  const clean = path.replace(/^\/+/, "");
  const isWindows =
    typeof navigator !== "undefined" && /windows/i.test(navigator.userAgent);
  return isWindows
    ? `http://bakwan.localhost/${clean}`
    : `bakwan://localhost/${clean}`;
}

export const tauriApi = {
  // System
  getEngineStatus: () => invoke<EngineStatusDto>("get_engine_status"),
  saveTextFile: (path: string, content: string) =>
    invoke<string>("save_text_file", { path, content }),
  getStartupFiles: () => invoke<string[]>("get_startup_files"),

  // Workspace & Settings
  workspaceGetState: () => invoke<WorkspaceData>("workspace_get_state"),
  workspaceAddRecent: (path: string, category?: string) =>
    invoke<WorkspaceData>("workspace_add_recent", { path, category }),
  workspaceToggleFavorite: (path: string) =>
    invoke<WorkspaceData>("workspace_toggle_favorite", { path }),
  workspaceSetTags: (path: string, tags: string[], category?: string) =>
    invoke<WorkspaceData>("workspace_set_tags", { path, tags, category }),
  workspaceRenameFile: (oldPath: string, newPath: string) =>
    invoke<WorkspaceData>("workspace_rename_file", { oldPath, newPath }),
  workspaceDeleteFile: (path: string, confirmed: boolean) =>
    invoke<WorkspaceData>("workspace_delete_file", { path, confirmed }),
  workspaceFindDuplicates: (paths: string[]) =>
    invoke<DuplicateGroup[]>("workspace_find_duplicates", { paths }),
  workspaceClearHistory: () =>
    invoke<WorkspaceData>("workspace_clear_history"),
  settingsGet: () => invoke<AppSettings>("settings_get"),
  settingsUpdate: (settings: AppSettings) =>
    invoke<AppSettings>("settings_update", { settings }),
  presetsSave: (name: string, params: EnhanceParams) =>
    invoke<CustomFilterPreset[]>("presets_save", { name, params }),
  presetsDelete: (id: string) =>
    invoke<CustomFilterPreset[]>("presets_delete", { id }),

  // PDF Toolkit & Viewer
  toolkitGetState: () => invoke<ToolkitStateDto>("toolkit_get_state"),
  toolkitClear: () => invoke<ToolkitStateDto>("toolkit_clear"),
  toolkitImportPdfs: (paths: string[]) =>
    invoke<ToolkitStateDto>("toolkit_import_pdfs", { paths }),
  toolkitGetMetadata: (sourceId: number) =>
    invoke<PdfMetadataDto>("toolkit_get_metadata", { sourceId }),
  toolkitRenderPageUrl: async (
    sourceId: number,
    pageIndex: number,
    maxDim: number,
  ): Promise<string> => {
    const raw = await invoke<ArrayBuffer | number[]>("toolkit_render_page", {
      sourceId,
      pageIndex,
      maxDim,
    });
    return toImageBlobUrl(raw);
  },
  pdfPageProtocolUrl: (
    sourceId: number,
    pageIndex: number,
    maxDim: number,
    priority: "high" | "normal" | "low" = "high",
  ) =>
    bakwanProtocolUrl(
      `pdf-page/${sourceId}/${pageIndex}/${Math.round(maxDim)}?priority=${priority}`,
    ),
  pdfTileProtocolUrl: (
    sourceId: number,
    pageIndex: number,
    fullW: number,
    fullH: number,
    tileX: number,
    tileY: number,
    tileW: number,
    tileH: number,
  ) =>
    bakwanProtocolUrl(
      `pdf-tile/${sourceId}/${pageIndex}/${Math.round(fullW)}/${Math.round(fullH)}/${Math.round(tileX)}/${Math.round(tileY)}/${Math.round(tileW)}/${Math.round(tileH)}`,
    ),
  toolkitPrefetchPages: (
    sourceId: number,
    pageIndices: number[],
    maxDim: number,
  ) =>
    invoke<void>("toolkit_prefetch_pages", {
      sourceId,
      pageIndices,
      maxDim,
    }),
  toolkitCancelRenders: (scope: string) =>
    invoke<void>("toolkit_cancel_renders", { scope }),
  toolkitSelectPreset: (preset: string, rangeExpr?: string) =>
    invoke<ToolkitStateDto>("toolkit_select_preset", { preset, rangeExpr }),
  toolkitTogglePage: (index: number, multi: boolean) =>
    invoke<ToolkitStateDto>("toolkit_toggle_page", { index, multi }),
  toolkitRotateSelected: (deltaDeg: number) =>
    invoke<ToolkitStateDto>("toolkit_rotate_selected", { deltaDeg }),
  toolkitDuplicateSelected: () =>
    invoke<ToolkitStateDto>("toolkit_duplicate_selected"),
  toolkitDeleteSelected: () =>
    invoke<ToolkitStateDto>("toolkit_delete_selected"),
  toolkitReorderPage: (fromIndex: number, toIndex: number) =>
    invoke<ToolkitStateDto>("toolkit_reorder_page", { fromIndex, toIndex }),
  toolkitUndo: () => invoke<ToolkitStateDto>("toolkit_undo"),
  toolkitRedo: () => invoke<ToolkitStateDto>("toolkit_redo"),
  toolkitExportPdf: (outPath: string, onlySelected: boolean) =>
    invoke<string>("toolkit_export_pdf", { outPath, onlySelected }),
  toolkitSplitPdf: (
    outDir: string,
    mode: SplitModePayload,
    baseName?: string,
  ) => invoke<string[]>("toolkit_split_pdf", { outDir, mode, baseName }),
  viewerGetPageText: (sourceId: number, pageIndex: number) =>
    invoke<string>("viewer_get_page_text", { sourceId, pageIndex }),
  viewerSearchText: (sourceId: number, query: string) =>
    invoke<ViewerSearchMatch[]>("viewer_search_text", { sourceId, query }),
  toolkitCropPages: (
    sourceId: number,
    pageIndices: number[],
    marginsPt: [number, number, number, number],
    outPath: string,
  ) =>
    invoke<string>("toolkit_crop_pages", {
      sourceId,
      pageIndices,
      marginsPt,
      outPath,
    }),
  toolkitResizePages: (
    sourceId: number,
    pageIndices: number[],
    widthPt: number,
    heightPt: number,
    outPath: string,
  ) =>
    invoke<string>("toolkit_resize_pages", {
      sourceId,
      pageIndices,
      widthPt,
      heightPt,
      outPath,
    }),
  toolkitAddBlankPage: (
    sourceId: number,
    insertAt: number,
    widthPt: number,
    heightPt: number,
    outPath: string,
  ) =>
    invoke<string>("toolkit_add_blank_page", {
      sourceId,
      insertAt,
      widthPt,
      heightPt,
      outPath,
    }),
  toolkitReplacePage: (
    sourceId: number,
    targetIdx: number,
    replacementPath: string,
    replIdx: number,
    outPath: string,
  ) =>
    invoke<string>("toolkit_replace_page", {
      sourceId,
      targetIdx,
      replacementPath,
      replIdx,
      outPath,
    }),
  toolkitUpdateMetadata: (
    inputPath: string,
    outPath: string,
    title?: string,
    author?: string,
    subject?: string,
    keywords?: string,
  ) =>
    invoke<string>("toolkit_update_metadata", {
      inputPath,
      outPath,
      title,
      author,
      subject,
      keywords,
    }),

  // Scanner
  scannerGetState: () => invoke<ScannerStateDto>("scanner_get_state"),
  scannerClear: () => invoke<ScannerStateDto>("scanner_clear"),
  scannerImportImages: (paths: string[]) =>
    invoke<ScannerStateDto>("scanner_import_images", { paths }),
  scannerImportBytes: (name: string, bytes: number[]) =>
    invoke<ScannerStateDto>("scanner_import_bytes", { name, bytes }),
  scannerSelectPage: (index: number) =>
    invoke<ScannerStateDto>("scanner_select_page", { index }),
  scannerGetImageUrl: async (
    pageId: number,
    kind: "raw" | "preview" | "warped",
  ): Promise<string> => {
    const raw = await invoke<ArrayBuffer | number[]>("scanner_get_image", {
      pageId,
      kind,
    });
    return toImageBlobUrl(raw);
  },
  scannerSetCorners: (
    pageId: number,
    corners: [[number, number], [number, number], [number, number], [number, number]],
  ) => invoke<ScannerStateDto>("scanner_set_corners", { pageId, corners }),
  scannerAutoDetectCorners: (pageId: number) =>
    invoke<ScannerStateDto>("scanner_auto_detect_corners", { pageId }),
  scannerRunScan: (pageId: number) =>
    invoke<ScannerStateDto>("scanner_run_scan", { pageId }),
  scannerRunBatchScan: (pageIds: number[]) =>
    invoke<ScannerStateDto>("scanner_run_batch_scan", { pageIds }),
  scannerUpdateEnhance: (pageId: number, params: EnhanceParams) =>
    invoke<ScannerStateDto>("scanner_update_enhance", { pageId, params }),
  scannerResetEnhance: (pageId: number) =>
    invoke<ScannerStateDto>("scanner_reset_enhance", { pageId }),
  scannerRotatePage: (pageId: number, deltaDeg: number) =>
    invoke<ScannerStateDto>("scanner_rotate_page", { pageId, deltaDeg }),
  scannerReorderPage: (fromIndex: number, toIndex: number) =>
    invoke<ScannerStateDto>("scanner_reorder_page", { fromIndex, toIndex }),
  scannerBookSplit: (pageId: number) =>
    invoke<ScannerStateDto>("scanner_book_split", { pageId }),
  scannerMergeIdCard: (frontId: number, backId: number) =>
    invoke<ScannerStateDto>("scanner_merge_id_card", { frontId, backId }),
  scannerSetViewMode: (showEnhanced: boolean) =>
    invoke<ScannerStateDto>("scanner_set_view_mode", { showEnhanced }),
  scannerSetExportConfig: (exportCfg: ExportConfig) =>
    invoke<ScannerStateDto>("scanner_set_export_config", { export: exportCfg }),
  scannerRemovePage: (pageId: number) =>
    invoke<ScannerStateDto>("scanner_remove_page", { pageId }),
  scannerExportPdf: (outPath: string, pageIds?: number[]) =>
    invoke<string>("scanner_export_pdf", { outPath, pageIds }),
  scannerExportImages: (
    outDir: string,
    format: "png" | "jpg",
    pageIds?: number[],
  ) => invoke<string[]>("scanner_export_images", { outDir, format, pageIds }),
  scannerSendToToolkit: (pageIds?: number[]) =>
    invoke<number>("scanner_send_to_toolkit", { pageIds }),

  // OCR & Jobs
  ocrStatus: () => invoke<OcrEngineStatus>("ocr_status"),
  ocrExtractPdfBatch: (
    sourceId: number,
    pageIndices: number[],
    mode: "auto" | "pdfium" | "windows_ocr" | "tesseract",
    lang?: string,
  ) =>
    invoke<OcrPageResultDto[]>("ocr_extract_pdf_batch", {
      sourceId,
      pageIndices,
      mode,
      lang,
    }),
  ocrExtractDetailed: (
    sourceId: number,
    pageIndex: number,
    mode: "auto" | "pdfium" | "windows_ocr" | "tesseract",
    lang?: string,
    extractTables = true,
  ) =>
    invoke<OcrDetailedDto>("ocr_extract_detailed", {
      sourceId,
      pageIndex,
      mode,
      lang,
      extractTables,
    }),
  ocrExportDocx: (pagesText: string[], outPath: string) =>
    invoke<string>("ocr_export_docx", { pagesText, outPath }),
  ocrExportSearchablePdf: (
    sourceId: number,
    pagesText: string[],
    outPath: string,
  ) =>
    invoke<string>("ocr_export_searchable_pdf", {
      sourceId,
      pagesText,
      outPath,
    }),
  cancelJob: (jobId: string) => invoke<boolean>("cancel_job", { jobId }),

  // Compress & Convert
  pdfCompress: (
    inputPath: string,
    outputPath: string,
    options: CompressOptions,
  ) => invoke<CompressReport>("pdf_compress", { inputPath, outputPath, options }),
  pdfConvertToImages: (
    inputPath: string,
    outDir: string,
    format: ImageExportFormat,
    dpi: number,
    pages?: number[],
  ) =>
    invoke<string[]>("pdf_convert_to_images", {
      inputPath,
      outDir,
      format,
      dpi,
      pages,
    }),
  pdfConvertToText: (inputPath: string, outputPath: string) =>
    invoke<string>("pdf_convert_to_text", { inputPath, outputPath }),
  pdfConvertToHtml: (inputPath: string, outputPath: string) =>
    invoke<string>("pdf_convert_to_html", { inputPath, outputPath }),
  pdfConvertToDocx: (inputPath: string, outputPath: string) =>
    invoke<string>("pdf_convert_to_docx", { inputPath, outputPath }),

  // Annotate & Security
  pdfApplyWatermark: (
    inputPath: string,
    outputPath: string,
    config: WatermarkConfig,
  ) => invoke<string>("pdf_apply_watermark", { inputPath, outputPath, config }),
  pdfApplyPageNumbers: (
    inputPath: string,
    outputPath: string,
    config: PageNumberConfig,
  ) =>
    invoke<string>("pdf_apply_page_numbers", { inputPath, outputPath, config }),
  pdfApplyHeaderFooter: (
    inputPath: string,
    outputPath: string,
    config: HeaderFooterConfig,
  ) =>
    invoke<string>("pdf_apply_header_footer", {
      inputPath,
      outputPath,
      config,
    }),
  pdfApplyAnnotations: (
    inputPath: string,
    outputPath: string,
    items: AnnotationItem[],
  ) =>
    invoke<string>("pdf_apply_annotations", { inputPath, outputPath, items }),
  pdfRemoveMetadata: (inputPath: string, outputPath: string) =>
    invoke<string>("pdf_remove_metadata", { inputPath, outputPath }),
  pdfRedact: (
    inputPath: string,
    outputPath: string,
    redactions: RedactionRect[],
  ) => invoke<string>("pdf_redact", { inputPath, outputPath, redactions }),
  pdfEncrypt: (
    inputPath: string,
    outputPath: string,
    userPassword: string,
    ownerPassword: string,
    allowPrint: boolean,
    allowCopy: boolean,
    allowModify: boolean,
  ) =>
    invoke<string>("pdf_encrypt", {
      inputPath,
      outputPath,
      userPassword,
      ownerPassword,
      allowPrint,
      allowCopy,
      allowModify,
    }),
  pdfDecrypt: (inputPath: string, outputPath: string, password: string) =>
    invoke<string>("pdf_decrypt", { inputPath, outputPath, password }),
  pdfInspectSecurity: (inputPath: string) =>
    invoke<PdfSecurityInfo>("pdf_inspect_security", { inputPath }),

  // Tools & Batch
  toolsScanQr: (path: string, pageIndex?: number) =>
    invoke<string[]>("tools_scan_qr", { path, pageIndex }),
  toolsClassifyDocument: (path: string) =>
    invoke<DocumentClassification>("tools_classify_document", { path }),
  toolsContactSheet: (
    imagePaths: string[],
    cols: number,
    rows: number,
    outputPath: string,
  ) =>
    invoke<string>("tools_contact_sheet", {
      imagePaths,
      cols,
      rows,
      outputPath,
    }),
  toolsComparePdfs: (pathA: string, pathB: string, pageIndex: number) =>
    invoke<PdfCompareResult>("tools_compare_pdfs", {
      pathA,
      pathB,
      pageIndex,
    }),
  toolsImposeBooklet: (inputPath: string, outputPath: string) =>
    invoke<string>("tools_impose_booklet", { inputPath, outputPath }),
  batchRun: (input: BatchTaskInput) =>
    invoke<BatchItemResult[]>("batch_run", { input }),
};
