import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import { buildDemoState, getDemoPreset } from "./demo";
import type {
  AppSettings,
  DesktopViewState,
  ModelId,
  ResultPathKind,
  WindowsEngineKind,
} from "./model";

const STATE_EVENT = "voxi://state";

export function getState(): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    return Promise.resolve(buildDemoState(demo, 0));
  }
  return invoke<DesktopViewState>("get_state");
}

export function startRecording(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("start_recording");
}

export function stopRecording(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("stop_recording");
}

export function reTranscribe(conversationId: string): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("re_transcribe", { conversationId });
}

export function selectRecording(conversationId: string): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("select_recording", { conversationId });
}

export function renameRecording(
  conversationId: string,
  title: string | null,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("rename_recording", {
    conversationId,
    title,
  });
}

export function deleteRecording(conversationId: string): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("delete_recording", { conversationId });
}

export function copyTranscript(): Promise<void> {
  return invoke<void>("copy_transcript");
}

export function copyResultPath(kind: ResultPathKind): Promise<void> {
  return invoke<void>("copy_result_path", { kind });
}

export function openResultFolder(): Promise<void> {
  return invoke<void>("open_result_folder");
}

export function updateSettings(settings: AppSettings): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("update_settings", { settings });
}

export function downloadModel(modelId: ModelId): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_model", { modelId });
}

export function downloadEngine(kind: WindowsEngineKind): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_engine", { kind });
}

export function cancelDownload(): Promise<void> {
  return invoke<void>("cancel_download");
}

export function checkPreflight(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("check_preflight");
}

export function copyDiagnostics(): Promise<void> {
  return invoke<void>("copy_diagnostics");
}

export function openPermissionSettings(kind: "microphone" | "screen_recording"): Promise<void> {
  return invoke<void>("open_permission_settings", { kind });
}

export function subscribeState(
  onState: (raw: DesktopViewState) => void,
): Promise<UnlistenFn> {
  const demo = getDemoPreset();
  if (demo === "recording") {
    let tick = 1;
    const id = window.setInterval(() => {
      onState(buildDemoState("recording", tick++));
    }, 60);
    return Promise.resolve(() => window.clearInterval(id));
  }
  if (demo !== null) {
    return Promise.resolve(() => {});
  }
  return listen<DesktopViewState>(STATE_EVENT, (event) => {
    onState(event.payload);
  });
}
