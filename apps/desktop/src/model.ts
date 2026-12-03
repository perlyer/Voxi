export type ModelId = "base" | "small" | "large_v3_turbo";
export type BackendMode = "auto" | "cpu" | "cuda" | "metal";
export type TranscriptionMode = "live" | "post_call";
export type WindowsEngineKind = "cpu" | "cuda";
export type DesktopStage =
  | "ready"
  | "recording"
  | "processing"
  | "result_ready"
  | "error";
export type ResultPathKind =
  | "markdown"
  | "json"
  | "microphone"
  | "system"
  | "folder";

export interface ModelInfo {
  id: ModelId;
  name: string;
  sizeMb: number;
  summary: string;
}

export const WHISPER_MODELS: readonly ModelInfo[] = [
  {
    id: "base",
    name: "Base",
    sizeMb: 148,
    summary: "Быстрая, работает на любом CPU",
  },
  {
    id: "small",
    name: "Small",
    sizeMb: 488,
    summary: "Баланс скорости и точности",
  },
  {
    id: "large_v3_turbo",
    name: "Large v3 Turbo",
    sizeMb: 574,
    summary: "Максимальная точность (Metal / NVIDIA CUDA)",
  },
];

export interface TranscriptTurn {
  start_ms: number;
  end_ms: number;
  speaker: string;
  track: "microphone" | "system";
  text: string;
}

export interface DownloadProgress {
  item: string;
  received_bytes: number;
  total_bytes: number;
}

export interface PreflightIssue {
  id: string;
  fatal: boolean;
  message: string;
}

export interface EngineStatusView {
  platform: string;
  server_found: boolean;
  server_path: string | null;
  can_auto_download_engine: boolean;
  installed_models: ModelId[];
  active_model_installed: boolean;
  download_progress: DownloadProgress | null;
  preflight_issues: PreflightIssue[];
}

export interface AppSettings {
  model_id: ModelId;
  backend: BackendMode;
  language: string;
  transcription_mode: TranscriptionMode;
  custom_vocabulary: string[];
  custom_binary_path: string | null;
  ui_language: string;
}

export interface RecordingStatusView {
  conversation_id: string;
  elapsed_ms: number;
  microphone_active: boolean;
  system_active: boolean;
  microphone_level: number;
  system_level: number;
  live_turns: TranscriptTurn[];
}

export interface ProcessingStatusView {
  conversation_id: string;
  stage_label: string;
  completed_segments: number;
  total_segments: number;
  percent: number;
}

export interface RecordingSummary {
  conversation_id: string;
  title: string;
  created_at_ms: number;
  duration_ms: number;
  status: string;
  storage_bytes: number;
  has_transcript: boolean;
  error_message: string | null;
}

export interface DesktopViewState {
  revision: number;
  stage: DesktopStage;
  engine: EngineStatusView;
  settings: AppSettings;
  recording: RecordingStatusView | null;
  processing: ProcessingStatusView | null;
  recordings: RecordingSummary[];
  selected_conversation_id: string | null;
  recording_title: string | null;
  turns: TranscriptTurn[];
  error_message: string | null;
}

export function formatMmSs(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / 1_000));
  const hours = Math.floor(totalSeconds / 3_600);
  const minutes = Math.floor((totalSeconds % 3_600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) {
    return `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
  }
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

export function formatStorageSize(bytes: number, lang = "ru"): string {
  const units =
    lang === "en" ? ["B", "KB", "MB", "GB"] : ["Б", "КБ", "МБ", "ГБ"];
  if (bytes < 1024) {
    return `${bytes} ${units[0]}`;
  }
  const kb = bytes / 1024;
  if (kb < 1024) {
    return `${Math.round(kb)} ${units[1]}`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb.toFixed(1)} ${units[2]}`;
  }
  return `${(mb / 1024).toFixed(2)} ${units[3]}`;
}

export function formatRecordingDateTime(unixMs: number, lang = "ru"): string {
  const date = new Date(unixMs);
  if (lang === "en") {
    return date.toLocaleString("en-US", {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    });
  }
  return date.toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function engineBadgeLabel(view: DesktopViewState): string {
  const isEn = view.settings.ui_language === "en";
  if (!view.engine.server_found) {
    return isEn ? "Setup Whisper" : "Настроить Whisper";
  }
  if (!view.engine.active_model_installed) {
    return isEn ? "Download Model" : "Скачать модель";
  }
  const model = WHISPER_MODELS.find((m) => m.id === view.settings.model_id);
  const backend =
    view.settings.backend === "auto"
      ? view.engine.platform === "macos"
        ? "Metal"
        : "Auto"
      : view.settings.backend.toUpperCase();
  return `${backend} · ${model?.name ?? view.settings.model_id}`;
}

export function parseDesktopViewState(raw: unknown): DesktopViewState | null {
  if (typeof raw !== "object" || raw === null) {
    return null;
  }
  const candidate = raw as Partial<DesktopViewState>;
  if (
    typeof candidate.revision !== "number" ||
    typeof candidate.stage !== "string" ||
    typeof candidate.engine !== "object" ||
    candidate.engine === null ||
    typeof candidate.settings !== "object" ||
    candidate.settings === null ||
    !Array.isArray(candidate.recordings) ||
    !Array.isArray(candidate.turns)
  ) {
    return null;
  }
  return candidate as DesktopViewState;
}
