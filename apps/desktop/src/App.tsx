import { useEffect, useRef, useState } from "react";

import "./styles.css";

import { AppShell } from "./components/AppShell";
import { AsciiOverlay } from "./components/AsciiEffects";
import { AskView } from "./components/AskView";
import { BrandMark } from "./components/BrandMark";
import { FailureView } from "./components/FailureView";
import { GraphView } from "./components/GraphView";
import { OnboardingView } from "./components/OnboardingView";
import { ProcessingView } from "./components/ProcessingView";
import { ReadyView } from "./components/ReadyView";
import { RecordingView } from "./components/RecordingView";
import { SettingsModal, type SettingsCategory } from "./components/SettingsModal";
import { Toast, ToastHost } from "./components/Toast";
import { TranscriptView } from "./components/TranscriptView";
import { getDemoPreset } from "./demo";
import { useDesktopState } from "./hooks/useDesktopState";
import { getStrings, resolveUiLang } from "./i18n";
import type { DesktopViewState, SidebarView } from "./model";

const ONBOARDING_DONE_KEY = "voxi.onboarding_completed";
const UI_LANG_KEY = "voxi.ui_language";

function readInitialUiLanguage(): string {
  try {
    const saved = window.localStorage.getItem(UI_LANG_KEY);
    if (saved === "ru" || saved === "en") {
      return saved;
    }
  } catch {
    // Ignore storage failures in restricted contexts.
  }
  if (typeof navigator !== "undefined") {
    return navigator.language.toLowerCase().startsWith("en") ? "en" : "ru";
  }
  return "ru";
}

function writeUiLanguage(lang: string): void {
  try {
    window.localStorage.setItem(UI_LANG_KEY, resolveUiLang(lang));
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}

function readOnboardingDone(): boolean {
  try {
    return window.localStorage.getItem(ONBOARDING_DONE_KEY) === "1";
  } catch {
    return false;
  }
}

function writeOnboardingDone(): void {
  try {
    window.localStorage.setItem(ONBOARDING_DONE_KEY, "1");
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}

function shouldAutoOpenOnboarding(view: DesktopViewState): boolean {
  if (readOnboardingDone()) return false;
  if (view.stage !== "ready" || view.recordings.length > 0) return false;
  return (
    !view.engine.server_found ||
    !view.engine.active_model_installed ||
    view.engine.preflight_issues.length > 0
  );
}

function Stage({
  view,
  desktop,
  activeView,
  askScope,
  showOnboarding,
  pendingSeek,
  onCompleteOnboarding,
  onStartFromOnboarding,
  onOpenOnboarding,
  onOpenSettings,
  onOpenRecording,
  onOpenCitation,
  onAskAboutCall,
  onCloseAsk,
  onNotify,
}: {
  view: DesktopViewState;
  desktop: ReturnType<typeof useDesktopState>;
  activeView: SidebarView;
  askScope: "all" | "current";
  showOnboarding: boolean;
  pendingSeek: { conversationId: string; ms: number; seq: number } | null;
  onCompleteOnboarding: () => void;
  onStartFromOnboarding: () => void;
  onOpenOnboarding: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
  onOpenRecording: (conversationId: string) => void;
  onOpenCitation: (conversationId: string, ms: number) => void;
  onAskAboutCall: () => void;
  onCloseAsk: () => void;
  onNotify: (message: string, isError?: boolean) => void;
}) {
  if (showOnboarding) {
    return (
      <OnboardingView
        view={view}
        pending={desktop.pending === "start"}
        pendingDownload={desktop.pending === "download"}
        onComplete={onCompleteOnboarding}
        onStartRecording={onStartFromOnboarding}
        onUpdateSettings={desktop.updateSettings}
        onDownloadModel={desktop.downloadModel}
        onDownloadEngine={desktop.downloadEngine}
        onDownloadSherpaEngine={desktop.downloadSherpaEngine}
        onCancelDownload={desktop.cancelDownload}
        onCheckPreflight={desktop.checkPreflight}
        onOpenPermissionSettings={desktop.openPermissionSettings}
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

  if (activeView === "ask") {
    return (
      <AskView
        view={view}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        initialScope={askScope}
        onOpenSettings={() => onOpenSettings("ai")}
        onUpdateSettings={desktop.updateSettings}
        onOpenCitation={onOpenCitation}
        onClose={onCloseAsk}
      />
    );
  }

  if (activeView === "graph") {
    return (
      <GraphView
        refreshKey={view.revision}
        uiLanguage={view.settings.ui_language}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        analyzingConversationId={view.analyzing_conversation_id}
        batchProgress={view.batch_progress}
        onOpenRecording={onOpenRecording}
        onAnalyzeRecording={desktop.analyzeRecording}
        onBatchAnalyze={desktop.batchAnalyzeUnanalyzed}
        onCancelBatch={desktop.cancelBatch}
        onOpenSettings={() => onOpenSettings("ai")}
      />
    );
  }

  if (view.stage === "ready") {
    return (
      <ReadyView
        view={view}
        pending={desktop.pending === "start"}
        onStart={desktop.startRecording}
        onOpenSettings={() => onOpenSettings("speech")}
        onOpenOnboarding={onOpenOnboarding}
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
        key={selectedId ?? "none"}
        conversationId={selectedId}
        audioBaseUrl={view.audio_base_url}
        turns={view.turns}
        analysis={view.analysis}
        audioTracks={view.audio_tracks}
        durationMs={selectedRec?.duration_ms ?? 0}
        relatedRecordings={view.related_recordings}
        recordingTitle={view.recording_title}
        recordingStatus={selectedRec?.status ?? null}
        canTranscribe={canTranscribe}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        defaultAnalysisPreset={view.settings.ai.analysis_preset ?? "auto"}
        analyzing={
          (selectedId !== null &&
            view.analyzing_conversation_id === selectedId) ||
          desktop.pending === "analyze"
        }
        initialSeek={
          pendingSeek && pendingSeek.conversationId === selectedId
            ? { ms: pendingSeek.ms, seq: pendingSeek.seq }
            : null
        }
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
        onAnalyze={(preset) => {
          if (selectedId) desktop.analyzeRecording(selectedId, preset);
        }}
        onRenameSpeaker={(oldName, newName) => {
          if (selectedId) desktop.renameSpeaker(selectedId, oldName, newName);
        }}
        onCopyAnalysis={desktop.copyAnalysis}
        onNotify={onNotify}
        onOpenSettings={onOpenSettings}
        onOpenRecording={onOpenRecording}
        onCopy={desktop.copyTranscript}
        onCopyPath={desktop.copyResultPath}
        onOpenFolder={desktop.openResultFolder}
        onAskAboutCall={onAskAboutCall}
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

function initialSidebarView(): SidebarView {
  const demo = getDemoPreset();
  if (demo === "graph") return "graph";
  if (demo === "ask") return "ask";
  return "library";
}

export function App() {
  const desktop = useDesktopState();
  const [activeView, setActiveView] = useState<SidebarView>(initialSidebarView);
  const [askScope, setAskScope] = useState<"all" | "current">("all");
  const lastNonAskViewRef = useRef<"library" | "graph">(
    initialSidebarView() === "graph" ? "graph" : "library",
  );
  const [pendingSeek, setPendingSeek] = useState<{
    conversationId: string;
    ms: number;
    seq: number;
  } | null>(null);
  const seekSeqRef = useRef(0);
  const [localToast, setLocalToast] = useState<{
    message: string;
    isError: boolean;
  } | null>(null);
  const [settingsCategory, setSettingsCategory] =
    useState<SettingsCategory | null>(() =>
      getDemoPreset() === "settings" ? "speech" : null,
    );
  const [onboardingOpen, setOnboardingOpen] = useState(
    () => getDemoPreset() === "onboarding",
  );
  const [onboardingAutoChecked, setOnboardingAutoChecked] = useState(
    () => getDemoPreset() !== null,
  );

  useEffect(() => {
    if (desktop.view === null) return;
    writeUiLanguage(desktop.view.settings.ui_language);
    if (
      desktop.view.stage === "recording" ||
      desktop.view.stage === "processing"
    ) {
      setActiveView("library");
    }
    if (!onboardingAutoChecked) {
      setOnboardingAutoChecked(true);
      if (shouldAutoOpenOnboarding(desktop.view)) {
        setOnboardingOpen(true);
      }
    }
  }, [desktop.view, onboardingAutoChecked]);

  if (desktop.view === null) {
    const bootStrings = getStrings(readInitialUiLanguage());
    return (
      <main className="app-shell app-shell--empty">
        <div className="app-main">
          <div className="boot-screen" role="status" aria-live="polite">
            <BrandMark className="boot-mark" mood="processing" />
            <h1 className="brand brand--boot">Voxi</h1>
            <p className="boot">{bootStrings.booting}</p>
            <p className="boot-sub">{bootStrings.bootingSubtitle}</p>
            <div className="boot-progress" aria-hidden="true">
              <span className="boot-progress__bar" />
            </div>
          </div>
        </div>
      </main>
    );
  }

  const showOnboarding =
    onboardingOpen &&
    (desktop.view.stage === "ready" || desktop.view.stage === "result_ready");

  const completeOnboarding = () => {
    writeOnboardingDone();
    setOnboardingOpen(false);
  };

  const startFromOnboarding = () => {
    writeOnboardingDone();
    setOnboardingOpen(false);
    desktop.startRecording();
  };

  const notifyLocal = (message: string, isError = false) => {
    setLocalToast({ message, isError });
    window.setTimeout(() => {
      setLocalToast((cur) => (cur?.message === message ? null : cur));
    }, 3_200);
  };

  const toast =
    desktop.notice !== null ||
    desktop.actionError !== null ||
    localToast !== null ? (
      <ToastHost>
        {desktop.notice !== null && (
          <Toast tone="success" message={desktop.notice} />
        )}
        {desktop.actionError !== null && (
          <Toast tone="error" message={desktop.actionError} />
        )}
        {localToast !== null && (
          <Toast
            tone={localToast.isError ? "error" : "success"}
            message={localToast.message}
          />
        )}
      </ToastHost>
    ) : null;

  const selectSidebarView = (next: SidebarView) => {
    if (next !== "ask") {
      lastNonAskViewRef.current = next;
    }
    setActiveView(next);
  };

  const toggleAskView = () => {
    setAskScope("all");
    setActiveView((cur) =>
      cur === "ask" ? lastNonAskViewRef.current : "ask",
    );
  };

  const handleAskAboutCall = () => {
    lastNonAskViewRef.current = "library";
    setAskScope("current");
    setActiveView("ask");
  };

  const handleOpenRecording = (conversationId: string) => {
    lastNonAskViewRef.current = "library";
    setActiveView("library");
    desktop.selectRecording(conversationId);
  };

  const handleOpenCitation = (conversationId: string, ms: number) => {
    seekSeqRef.current += 1;
    setPendingSeek({ conversationId, ms, seq: seekSeqRef.current });
    lastNonAskViewRef.current = "library";
    setActiveView("library");
    if (desktop.view?.selected_conversation_id !== conversationId) {
      desktop.selectRecording(conversationId);
    }
  };

  const openSettings = (category: SettingsCategory = "speech") => {
    setSettingsCategory(category);
  };

  return (
    <>
      <AsciiOverlay
        transitionKey={`${desktop.view.stage}:${activeView}:${showOnboarding ? "onboard" : "main"}:${desktop.view.selected_conversation_id ?? ""}`}
      />
      <AppShell
        view={desktop.view}
        activeView={activeView}
        newRecordingPending={desktop.pending === "start"}
        selectionLocked={desktop.view.stage === "recording"}
        hideSidebar={showOnboarding}
        onChangeView={selectSidebarView}
        onToggleAsk={toggleAskView}
        onSelectRecording={handleOpenRecording}
        onRenameRecording={desktop.renameRecording}
        onDeleteRecording={desktop.deleteRecording}
        onNewRecording={() => {
          lastNonAskViewRef.current = "library";
          setActiveView("library");
          desktop.startRecording();
        }}
        onOpenSettings={openSettings}
        onUpdateSettings={desktop.updateSettings}
        toast={toast}
      >
        <Stage
          view={desktop.view}
          desktop={desktop}
          activeView={activeView}
          askScope={askScope}
          showOnboarding={showOnboarding}
          pendingSeek={pendingSeek}
          onCompleteOnboarding={completeOnboarding}
          onStartFromOnboarding={startFromOnboarding}
          onOpenOnboarding={() => setOnboardingOpen(true)}
          onOpenSettings={openSettings}
          onOpenRecording={handleOpenRecording}
          onOpenCitation={handleOpenCitation}
          onAskAboutCall={handleAskAboutCall}
          onCloseAsk={() => setActiveView(lastNonAskViewRef.current)}
          onNotify={notifyLocal}
        />
      </AppShell>

      {settingsCategory !== null && (
        <SettingsModal
          view={desktop.view}
          pendingDownload={desktop.pending === "download"}
          initialCategory={settingsCategory}
          onClose={() => setSettingsCategory(null)}
          onSaveSettings={desktop.updateSettings}
          onDownloadModel={desktop.downloadModel}
          onDownloadEngine={desktop.downloadEngine}
          onDownloadSherpaEngine={desktop.downloadSherpaEngine}
          onDeleteStorageItems={desktop.deleteStorageItems}
          onCancelDownload={desktop.cancelDownload}
          onCheckPreflight={desktop.checkPreflight}
          onCopyDiagnostics={desktop.copyDiagnostics}
          onOpenOnboarding={() => setOnboardingOpen(true)}
          onStartLlamaServer={desktop.startLlamaServer}
          onStopLlamaServer={desktop.stopLlamaServer}
          onDownloadLlamaModel={desktop.downloadLlamaModel}
        />
      )}
    </>
  );
}
