import { useState } from "react";

import "./styles.css";

import { AppShell } from "./components/AppShell";
import { FailureView } from "./components/FailureView";
import { ProcessingView } from "./components/ProcessingView";
import { ReadyView } from "./components/ReadyView";
import { RecordingView } from "./components/RecordingView";
import { SettingsModal } from "./components/SettingsModal";
import { Toast, ToastHost } from "./components/Toast";
import { TranscriptView } from "./components/TranscriptView";
import { getDemoPreset } from "./demo";
import { useDesktopState } from "./hooks/useDesktopState";
import { getStrings } from "./i18n";
import type { DesktopViewState } from "./model";

function Stage({
  view,
  desktop,
  onOpenSettings,
}: {
  view: DesktopViewState;
  desktop: ReturnType<typeof useDesktopState>;
  onOpenSettings: () => void;
}) {
  if (view.stage === "ready") {
    return (
      <ReadyView
        view={view}
        pending={desktop.pending === "start"}
        onStart={desktop.startRecording}
        onOpenSettings={onOpenSettings}
      />
    );
  }

  if (view.stage === "recording" && view.recording !== null) {
    return (
      <RecordingView
        recording={view.recording}
        transcriptionMode={view.settings.transcription_mode}
        pending={desktop.pending === "stop"}
        uiLanguage={view.settings.ui_language}
        onStop={desktop.stopRecording}
      />
    );
  }

  if (view.stage === "processing" && view.processing !== null) {
    return (
      <ProcessingView
        processing={view.processing}
        uiLanguage={view.settings.ui_language}
      />
    );
  }

  if (view.stage === "result_ready") {
    const selectedId = view.selected_conversation_id;
    const selectedRec = view.recordings.find(
      (r) => r.conversation_id === selectedId,
    );
    const canTranscribe =
      view.engine.server_found && view.engine.active_model_installed;

    return (
      <TranscriptView
        turns={view.turns}
        recordingTitle={view.recording_title}
        recordingStatus={selectedRec?.status ?? null}
        canTranscribe={canTranscribe}
        pending={desktop.pending}
        copyFlashKey={desktop.copyFlashKey}
        pathCopyFlashKey={desktop.pathCopyFlashKey}
        uiLanguage={view.settings.ui_language}
        onRenameRecording={(title) => {
          if (selectedId) desktop.renameRecording(selectedId, title);
        }}
        onReTranscribe={() => {
          if (selectedId) desktop.reTranscribe(selectedId);
        }}
        onOpenSettings={onOpenSettings}
        onCopy={desktop.copyTranscript}
        onCopyPath={desktop.copyResultPath}
        onOpenFolder={desktop.openResultFolder}
      />
    );
  }

  return (
    <FailureView
      message={
        view.error_message ?? getStrings(view.settings.ui_language).defaultError
      }
      uiLanguage={view.settings.ui_language}
      onNewRecording={desktop.startRecording}
      onOpenSettings={onOpenSettings}
      pending={desktop.pending === "start"}
    />
  );
}

export function App() {
  const desktop = useDesktopState();
  const [settingsOpen, setSettingsOpen] = useState(
    () => getDemoPreset() === "settings",
  );

  if (desktop.view === null) {
    return (
      <main className="app-shell app-shell--empty">
        <div className="app-main">
          <p className="boot" role="status">
            Запуск Voxi
          </p>
        </div>
      </main>
    );
  }

  const toast =
    desktop.notice !== null || desktop.actionError !== null ? (
      <ToastHost>
        {desktop.notice !== null && (
          <Toast tone="success" message={desktop.notice} />
        )}
        {desktop.actionError !== null && (
          <Toast tone="error" message={desktop.actionError} />
        )}
      </ToastHost>
    ) : null;

  return (
    <>
      <AppShell
        view={desktop.view}
        newRecordingPending={desktop.pending === "start"}
        selectionLocked={desktop.view.stage === "recording"}
        onSelectRecording={desktop.selectRecording}
        onRenameRecording={desktop.renameRecording}
        onDeleteRecording={desktop.deleteRecording}
        onNewRecording={desktop.startRecording}
        onOpenSettings={() => setSettingsOpen(true)}
        toast={toast}
      >
        <Stage
          view={desktop.view}
          desktop={desktop}
          onOpenSettings={() => setSettingsOpen(true)}
        />
      </AppShell>

      {settingsOpen && (
        <SettingsModal
          view={desktop.view}
          pendingDownload={desktop.pending === "download"}
          onClose={() => setSettingsOpen(false)}
          onSaveSettings={desktop.updateSettings}
          onDownloadModel={desktop.downloadModel}
          onDownloadEngine={desktop.downloadEngine}
          onCancelDownload={desktop.cancelDownload}
          onCheckPreflight={desktop.checkPreflight}
          onCopyDiagnostics={desktop.copyDiagnostics}
        />
      )}
    </>
  );
}
