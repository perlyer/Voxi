import { useCallback, useEffect, useRef, useState } from "react";

import * as api from "../api";
import {
  parseDesktopViewState,
  type AppSettings,
  type DesktopViewState,
  type ModelId,
  type ResultPathKind,
  type WindowsEngineKind,
} from "../model";

export type PendingAction =
  | "start"
  | "stop"
  | "re_transcribe"
  | "copy"
  | "copy_path"
  | "open_folder"
  | "select_recording"
  | "rename_recording"
  | "delete_recording"
  | "update_settings"
  | "download"
  | "preflight"
  | "diagnostics"
  | null;

export interface UseDesktopStateResult {
  view: DesktopViewState | null;
  pending: PendingAction;
  actionError: string | null;
  notice: string | null;
  copyFlashKey: number;
  pathCopyFlashKey: number;
  startRecording: () => void;
  stopRecording: () => void;
  reTranscribe: (conversationId: string) => void;
  selectRecording: (conversationId: string) => void;
  renameRecording: (conversationId: string, title: string | null) => void;
  deleteRecording: (conversationId: string) => void;
  copyTranscript: () => void;
  copyResultPath: (kind: ResultPathKind) => void;
  openResultFolder: () => void;
  updateSettings: (settings: AppSettings) => Promise<void>;
  downloadModel: (modelId: ModelId) => void;
  downloadEngine: (kind: WindowsEngineKind) => void;
  cancelDownload: () => void;
  checkPreflight: () => void;
  copyDiagnostics: () => void;
  openPermissionSettings: (kind: "microphone" | "screen_recording") => void;
  clearError: () => void;
}

function scheduleFrame(callback: () => void): () => void {
  if (typeof requestAnimationFrame === "function") {
    const frame = requestAnimationFrame(() => callback());
    return () => cancelAnimationFrame(frame);
  }
  const timer = setTimeout(callback, 0);
  return () => clearTimeout(timer);
}

export function useDesktopState(): UseDesktopStateResult {
  const [view, setView] = useState<DesktopViewState | null>(null);
  const [pending, setPending] = useState<PendingAction>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [copyFlashKey, setCopyFlashKey] = useState(0);
  const [pathCopyFlashKey, setPathCopyFlashKey] = useState(0);

  const pendingRef = useRef<PendingAction>(null);
  const revisionRef = useRef<number>(-1);

  const applyRaw = useCallback((raw: unknown) => {
    const parsed = parseDesktopViewState(raw);
    if (parsed === null || parsed.revision <= revisionRef.current) {
      return;
    }
    revisionRef.current = parsed.revision;
    setView(parsed);
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let buffered: DesktopViewState | null = null;
    let cancelFrame: (() => void) | null = null;

    const flush = () => {
      cancelFrame = null;
      const next = buffered;
      buffered = null;
      if (next !== null && !cancelled) {
        applyRaw(next);
      }
    };

    const receive = (raw: DesktopViewState) => {
      if (
        buffered === null ||
        raw.revision > buffered.revision
      ) {
        buffered = raw;
      }
      if (cancelFrame === null) {
        cancelFrame = scheduleFrame(flush);
      }
    };

    void (async () => {
      try {
        unlisten = await api.subscribeState(receive);
        const snapshot = await api.getState();
        if (!cancelled) {
          applyRaw(snapshot);
        }
      } catch (err) {
        if (!cancelled) {
          setActionError(err instanceof Error ? err.message : String(err));
        }
      }
    })();

    return () => {
      cancelled = true;
      cancelFrame?.();
      unlisten?.();
    };
  }, [applyRaw]);

  useEffect(() => {
    if (notice === null) return;
    const t = window.setTimeout(() => setNotice(null), 2400);
    return () => window.clearTimeout(t);
  }, [notice]);

  const runAction = useCallback(
    async <T,>(
      action: Exclude<PendingAction, null>,
      fn: () => Promise<T>,
      onSuccess?: (result: T) => void,
    ) => {
      if (pendingRef.current !== null && action !== "download") {
        return;
      }
      pendingRef.current = action;
      setPending(action);
      setActionError(null);
      try {
        const res = await fn();
        onSuccess?.(res);
      } catch (err) {
        setActionError(err instanceof Error ? err.message : String(err));
      } finally {
        pendingRef.current = null;
        setPending(null);
      }
    },
    [],
  );

  return {
    view,
    pending,
    actionError,
    notice,
    copyFlashKey,
    pathCopyFlashKey,
    startRecording: () => void runAction("start", api.startRecording, applyRaw),
    stopRecording: () => void runAction("stop", api.stopRecording, applyRaw),
    reTranscribe: (id) =>
      void runAction("re_transcribe", () => api.reTranscribe(id), applyRaw),
    selectRecording: (id) =>
      void runAction("select_recording", () => api.selectRecording(id), applyRaw),
    renameRecording: (id, title) =>
      void runAction("rename_recording", () => api.renameRecording(id, title), applyRaw),
    deleteRecording: (id) =>
      void runAction("delete_recording", () => api.deleteRecording(id), applyRaw),
    copyTranscript: () =>
      void runAction("copy", api.copyTranscript, () => {
        setCopyFlashKey((k) => k + 1);
      }),
    copyResultPath: (kind) =>
      void runAction("copy_path", () => api.copyResultPath(kind), () => {
        setPathCopyFlashKey((k) => k + 1);
      }),
    openResultFolder: () => void runAction("open_folder", api.openResultFolder),
    updateSettings: (settings) =>
      runAction("update_settings", () => api.updateSettings(settings), (res) => {
        applyRaw(res);
        setNotice("Настройки сохранены");
      }),
    downloadModel: (modelId) =>
      void runAction("download", () => api.downloadModel(modelId), (res) => {
        applyRaw(res);
        setNotice("Модель загружена и активирована");
      }),
    downloadEngine: (kind) =>
      void runAction("download", () => api.downloadEngine(kind), (res) => {
        applyRaw(res);
        setNotice("Движок whisper.cpp установлен");
      }),
    cancelDownload: () => {
      void api.cancelDownload();
    },
    checkPreflight: () => void runAction("preflight", api.checkPreflight, applyRaw),
    copyDiagnostics: () =>
      void runAction("diagnostics", api.copyDiagnostics, () => {
        setNotice("Диагностический отчёт скопирован");
      }),
    openPermissionSettings: (kind) => {
      void api.openPermissionSettings(kind);
    },
    clearError: () => setActionError(null),
  };
}
