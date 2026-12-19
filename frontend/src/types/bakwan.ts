export type AppMode =
  | "Workspace"
  | "Viewer"
  | "Scanner"
  | "PdfToolkit"
  | "Annotate"
  | "Optimize"
  | "Security"
  | "Batch"
  | "Tools"
  | "Settings";

export type EnhancePreset =
  | "Original"
  | "MagicColor"
  | "BwAdaptive"
  | "GrayscaleCrisp";

export interface EnhanceParams {
  preset: EnhancePreset;
  brightness: number;
  contrast: number;
  sharpness: number;
  auto_enhance?: boolean;
  document_filter?: boolean;
  saturation?: number;
  exposure?: number;
  white_balance?: number;
  noise_reduction?: number;
  shadow_removal?: boolean;
  shadow_strength?: number;
  background_removal?: boolean;
}

export type PageSize =
  | "A4"
  | "Letter"
  | "FitToImage"
  | { Custom: { width_mm: number; height_mm: number } };

export interface ExportConfig {
  page_size: PageSize;
  jpeg_quality: number;
}

export interface ScannedPageDto {
  id: number;
  name: string;
  rawDims: [number, number];
  corners: [
    [number, number],
    [number, number],
    [number, number],
    [number, number],
  ];
  rotationDeg: number;
  params: EnhanceParams;
  scanned: boolean;
  previewDirty: boolean;
  fileSizeBytes: number | null;
}

export interface ScannerStateDto {
  pages: ScannedPageDto[];
  selected: number | null;
  showEnhanced: boolean;
  export: ExportConfig;
}

export interface ScannerProgressEvent {
  current: number;
  total: number;
  pageId: number;
  pageName: string;
  stage: string;
  percent: number;
}

export interface ToolkitSourceDto {
  id: number;
  name: string;
  path: string;
  pageCount: number;
  isImageSource: boolean;
  fileSizeBytes: number | null;
}

export interface ToolkitPageDto {
  uid: number;
  sourceId: number;
  sourcePageIndex: number;
  rotationDeg: number;
  sourceName: string;
}

export interface ToolkitStateDto {
  sources: ToolkitSourceDto[];
  pages: ToolkitPageDto[];
  selected: number[];
  rangeInput: string;
  canUndo: boolean;
  canRedo: boolean;
}

export type SplitModePayload =
  | { EveryN: number }
  | { CustomRanges: string }
  | "ExplodeAll";

export interface PdfMetadataDto {
  pageCount: number;
  title: string | null;
  author: string | null;
  pageWidthPt: number;
  pageHeightPt: number;
}

export interface OcrEngineStatus {
  pdfiumTextAvailable: boolean;
  tesseractAvailable: boolean;
  windowsOcrAvailable?: boolean;
  tesseractVersion: string | null;
  availableLanguages: string[];
}

export interface EngineStatusDto {
  pdfiumAvailable: boolean;
  ocr: OcrEngineStatus;
}

export interface OcrPageResultDto {
  pageIndex: number;
  engineUsed: string;
  text: string;
}

export interface OcrDetailedDto {
  pageIndex: number;
  engineUsed: string;
  text: string;
  confidence: number | null;
  tables: string[][][];
  detectedLang: string;
}

export interface JobProgress {
  jobId: string;
  stage: string;
  current: number;
  total: number;
  message: string;
}

export interface ViewerSearchMatch {
  pageIndex: number;
  snippet: string;
}

export interface AppSettings {
  theme: "dark" | "light" | "system";
  language: "id" | "en";
  defaultExportDir: string;
  defaultExportFormat: string;
  scannerDefaultPreset: string;
  ocrLang: string;
  compressionPreset: string;
  maxConcurrency: number;
  rememberHistory: boolean;
}

export interface RecentDocEntry {
  path: string;
  name: string;
  sizeBytes: number;
  modifiedTs: number;
  pageCount: number;
  sha256: string;
  thumbKey?: string | null;
  favorite: boolean;
  tags: string[];
  category: string;
  lastOpenedTs: number;
}

export interface ProcessingHistoryEntry {
  id: string;
  kind: string;
  label: string;
  status: string;
  timestamp: number;
  outputPath: string | null;
  detail: string | null;
}

export interface CustomFilterPreset {
  id: string;
  name: string;
  params: EnhanceParams;
}

export interface WorkspaceData {
  recents: RecentDocEntry[];
  history: ProcessingHistoryEntry[];
  customPresets: CustomFilterPreset[];
}

export type CompressPreset = "screen" | "ebook" | "printer" | "custom";

export interface CompressOptions {
  preset: CompressPreset;
  targetDpi: number;
  jpegQuality: number;
  grayscale: boolean;
  removeMetadata: boolean;
  losslessStreams: boolean;
}

export interface CompressReport {
  originalBytes: number;
  compressedBytes: number;
  savedPercent: number;
  imagesRecompressed: number;
  outputPath: string;
}

export type ImageExportFormat = "jpg" | "png" | "tiff";

export interface WatermarkConfig {
  text: string;
  opacity: number;
  angleDeg: number;
  fontSize: number;
  colorRgb: [number, number, number];
  pages: number[] | null;
}

export type PageNumberPosition =
  | "bottomCenter"
  | "bottomRight"
  | "bottomLeft"
  | "topCenter"
  | "topRight";

export interface PageNumberConfig {
  position: PageNumberPosition;
  format: string;
  startNumber: number;
  fontSize: number;
}

export interface HeaderFooterConfig {
  headerLeft: string;
  headerCenter: string;
  headerRight: string;
  footerLeft: string;
  footerCenter: string;
  footerRight: string;
  fontSize: number;
}

export type AnnotationItem =
  | {
      type: "text";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      text: string;
      fontSize: number;
      colorRgb: [number, number, number];
      opacity: number;
    }
  | {
      type: "highlight";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      wNorm: number;
      hNorm: number;
      colorRgb: [number, number, number];
      opacity: number;
    }
  | {
      type: "underline" | "strikethrough";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      wNorm: number;
      colorRgb: [number, number, number];
    }
  | {
      type: "rect" | "circle";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      wNorm: number;
      hNorm: number;
      colorRgb: [number, number, number];
      strokeWidth: number;
      opacity: number;
    }
  | {
      type: "line" | "arrow";
      pageIndex: number;
      x1Norm: number;
      y1Norm: number;
      x2Norm: number;
      y2Norm: number;
      colorRgb: [number, number, number];
      strokeWidth: number;
    }
  | {
      type: "freehand";
      pageIndex: number;
      points: [number, number][];
      colorRgb: [number, number, number];
      strokeWidth: number;
      opacity: number;
    }
  | {
      type: "stickyNote";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      text: string;
    }
  | {
      type: "imageStamp" | "signatureStamp";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      wNorm: number;
      hNorm: number;
      pngBytes: number[];
    }
  | {
      type: "redactionBox";
      pageIndex: number;
      xNorm: number;
      yNorm: number;
      wNorm: number;
      hNorm: number;
    };

export interface RedactionRect {
  pageIndex: number;
  xNorm: number;
  yNorm: number;
  wNorm: number;
  hNorm: number;
}

export interface PdfSecurityInfo {
  isEncrypted: boolean;
  hasSignatureFields: boolean;
  pageCount: number;
  pdfVersion: string;
  title: string | null;
  author: string | null;
}

export interface DocumentClassification {
  category: string;
  suggestedFilename: string;
}

export interface DuplicateGroup {
  sha256: string;
  paths: string[];
  sizeBytes: number;
}

export interface PdfCompareResult {
  pageIndex: number;
  textDiff: string[];
  pixelDiffPercent: number;
  diffPngBytes: number[];
}

export interface BatchTaskInput {
  operation:
    | "compress"
    | "convert_images"
    | "convert_txt"
    | "convert_docx"
    | "ocr"
    | "watermark"
    | "rename"
    | "enhance";
  paths: string[];
  outDir: string;
  paramText?: string;
}

export interface BatchItemResult {
  inputPath: string;
  outputPath: string | null;
  ok: boolean;
  error: string | null;
}
