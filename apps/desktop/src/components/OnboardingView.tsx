import { useState } from "react";

import { dispatchAsciiTransition } from "../asciiFx";
import { getStrings } from "../i18n";
import {
  ASR_MODELS,
  defaultModelForEngine,
  engineBadgeLabel,
  formatStorageSize,
  modelsForEngine,
  type AppSettings,
  type AsrEngine,
  type DesktopViewState,
  type ModelId,
  type TranscriptionMode,
  type WindowsEngineKind,
} from "../model";
import { AcousticWaveField, BrandMark } from "./BrandMark";
import { IconCheck, IconOpenAi, IconRecordDot, IconSber } from "./icons";

export interface OnboardingViewProps {
  view: DesktopViewState;
  pending: boolean;
  pendingDownload: boolean;
  onComplete: () => void;
  onStartRecording: () => void;
  onUpdateSettings: (settings: AppSettings) => Promise<void>;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onDownloadSherpaEngine: () => void;
  onCancelDownload: () => void;
  onCheckPreflight: () => void;
  onOpenPermissionSettings: (kind: "microphone" | "screen_recording") => void;
}

export function OnboardingView({
  view,
  pending,
  pendingDownload,
  onComplete,
  onStartRecording,
  onUpdateSettings,
  onDownloadModel,
  onDownloadEngine,
  onDownloadSherpaEngine,
  onCancelDownload,
  onCheckPreflight,
  onOpenPermissionSettings,
}: OnboardingViewProps) {
  const [step, setStep] = useState(0);
  const lang = view.settings.ui_language;
  const strings = getStrings(lang);
  const s = strings.onboarding;
  const setS = strings.settings;

  const download = view.engine.download_progress;
  const downloadPercent =
    download && download.total_bytes > 0
      ? Math.min(
          100,
          Math.round((download.received_bytes / download.total_bytes) * 100),
        )
      : 0;

  const activeEngine: AsrEngine = view.settings.asr_engine ?? "whisper";
  const activeModel =
    ASR_MODELS.find((m) => m.id === view.settings.model_id) ?? ASR_MODELS[0];
  const isGigaAm = activeEngine === "giga_am";
  const visibleModels = modelsForEngine(activeEngine);
  const readyForAsr =
    view.engine.server_found && view.engine.active_model_installed;

  const updateSettingsField = (patch: Partial<AppSettings>) => {
    void onUpdateSettings({
      ...view.settings,
      ...patch,
    });
  };

  const selectEngine = (nextEngine: AsrEngine) => {
    if (activeEngine === nextEngine) return;
    const installedForEngine = view.engine.installed_models.find(
      (id) => ASR_MODELS.find((m) => m.id === id)?.engine === nextEngine,
    );
    updateSettingsField({
      asr_engine: nextEngine,
      model_id: installedForEngine ?? defaultModelForEngine(nextEngine),
    });
  };

  const goToStep = (nextStep: number) => {
    const clamped = Math.max(0, Math.min(3, nextStep));
    if (clamped === step) return;
    dispatchAsciiTransition(".onboard-panel");
    setStep(clamped);
  };

  return (
    <section
      className="screen screen--onboarding"
      aria-label={s.screenLabel}
    >
      <header className="onboard-top">
        <div className="onboard-steps" role="tablist" aria-label={s.screenLabel}>
          {s.steps.map((label, idx) => (
            <button
              key={label}
              type="button"
              role="tab"
              aria-selected={step === idx}
              className={`onboard-step-chip ${
                step === idx ? "is-active" : idx < step ? "is-done" : ""
              }`}
              onClick={() => goToStep(idx)}
            >
              <span>{label}</span>
            </button>
          ))}
        </div>
        <button
          type="button"
          className="btn btn--ghost btn--compact"
          onClick={onComplete}
        >
          <span>{s.skip}</span>
        </button>
      </header>

      <div className="onboard-grid">
        <div className="onboard-brand-card">
          <div className="onboard-mic-anchor">
            <AcousticWaveField mood="idle" />
            <BrandMark
              className="brand-mark brand-mark--onboard-mic"
              showDots={false}
              mood="idle"
            />
          </div>
          <h1 className="brand brand--onboard">Voxi</h1>
          <span
            className={`engine-pill ${readyForAsr ? "is-ready" : "is-setup"}`}
          >
            <span className="engine-pill__icon" aria-hidden="true">
              {(view.settings.asr_engine ?? "whisper") === "giga_am" ? (
                <IconSber />
              ) : (
                <IconOpenAi />
              )}
            </span>
            <span>{engineBadgeLabel(view)}</span>
          </span>
          <p className="onboard-brand-card__meta">
            {view.engine.platform.toUpperCase()} · FLAC 48kHz ·{" "}
            {activeModel.name}
          </p>
        </div>

        <div className="onboard-panel">
          <div key={step} className="onboard-panel__body">
          {step === 0 && (
            <>
              <span className="onboard-tag">{s.welcomeTag}</span>
              <h2 className="onboard-title">{s.welcomeTitle}</h2>
              <p className="onboard-copy">{s.welcomeCopy}</p>

              <div className="onboard-list">
                <div className="onboard-check-row">
                  <div>
                    <div className="onboard-check-row__title">
                      {s.featureDualTrackTitle}
                    </div>
                    <div className="onboard-check-row__sub">
                      {s.featureDualTrackDesc}
                    </div>
                  </div>
                  <span className="onboard-badge is-ok">FLAC ×2</span>
                </div>

                <div className="onboard-check-row">
                  <div>
                    <div className="onboard-check-row__title">
                      {s.featureLocalTitle}
                    </div>
                    <div className="onboard-check-row__sub">
                      {s.featureLocalDesc}
                    </div>
                  </div>
                  <span className="onboard-badge is-ok">LOCAL</span>
                </div>
              </div>

              <div className="onboard-lang-row">
                <span className="onboard-check-row__sub">{s.languageLabel}</span>
                <div className="onboard-lang-pills">
                  <button
                    type="button"
                    className={`btn btn--compact ${
                      lang !== "en" ? "btn--primary" : "btn--ghost"
                    }`}
                    onClick={() => updateSettingsField({ ui_language: "ru" })}
                  >
                    <span>Русский</span>
                  </button>
                  <button
                    type="button"
                    className={`btn btn--compact ${
                      lang === "en" ? "btn--primary" : "btn--ghost"
                    }`}
                    onClick={() => updateSettingsField({ ui_language: "en" })}
                  >
                    <span>English</span>
                  </button>
                </div>
              </div>
            </>
          )}

          {step === 1 && (
            <>
              <span className="onboard-tag">{s.envTag}</span>
              <h2 className="onboard-title">{s.envTitle}</h2>
              <p className="onboard-copy">{s.envCopy}</p>

              <div className="onboard-lang-row">
                <span className="onboard-check-row__sub">
                  {setS.asrEngineLabel}
                </span>
                <div className="onboard-lang-pills">
                  {(["whisper", "giga_am"] as AsrEngine[]).map((engineId) => (
                    <button
                      key={engineId}
                      type="button"
                      className={`btn btn--compact ${
                        view.settings.asr_engine === engineId
                          ? "btn--primary"
                          : "btn--ghost"
                      }`}
                      onClick={() => selectEngine(engineId)}
                    >
                      <span>{setS.asrEngines[engineId]}</span>
                    </button>
                  ))}
                </div>
              </div>

              <div className="onboard-list">
                <div className="onboard-check-row">
                  <div>
                    <div className="onboard-check-row__title">
                      {isGigaAm ? "sherpa-onnx-offline" : "whisper-server"}
                    </div>
                    <div className="onboard-check-row__sub">
                      {view.engine.server_found
                        ? s.engineReadyLabel(view.engine.server_path)
                        : isGigaAm
                          ? setS.gigaAmMissingHint
                          : s.engineMissingLabel}
                    </div>
                  </div>
                  <span
                    className={`onboard-badge ${
                      view.engine.server_found ? "is-ok" : "is-warn"
                    }`}
                  >
                    {view.engine.server_found ? "OK" : "SETUP"}
                  </span>
                </div>

                {!isGigaAm &&
                  !view.engine.server_found &&
                  view.engine.platform === "macos" && (
                    <p className="onboard-hint">{s.macInstallHint}</p>
                  )}

                {!isGigaAm &&
                  !view.engine.server_found &&
                  view.engine.can_auto_download_engine && (
                    <div className="onboard-btn-row">
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={() => onDownloadEngine("cpu")}
                      >
                        <span>{setS.downloadCpu}</span>
                      </button>
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={() => onDownloadEngine("cuda")}
                      >
                        <span>{setS.downloadCuda}</span>
                      </button>
                    </div>
                  )}

                {isGigaAm &&
                  !view.engine.sherpa_found &&
                  view.engine.can_auto_download_sherpa && (
                    <div className="onboard-btn-row">
                      <button
                        type="button"
                        className="btn btn--primary btn--compact"
                        disabled={pendingDownload || download !== null}
                        onClick={onDownloadSherpaEngine}
                      >
                        <span>
                          {setS.downloadSherpa(
                            view.engine.platform === "windows"
                              ? 30
                              : view.engine.platform === "linux"
                                ? 27
                                : 20,
                          )}
                        </span>
                      </button>
                    </div>
                  )}

                {view.engine.preflight_issues.length === 0 ? (
                  <div className="onboard-check-row">
                    <div className="onboard-check-row__title">
                      {s.envAllGood}
                    </div>
                    <span className="onboard-badge is-ok">OK</span>
                  </div>
                ) : (
                  view.engine.preflight_issues.map((issue) => (
                    <div key={issue.id} className="onboard-check-row">
                      <div className="onboard-check-row__sub">
                        {issue.message}
                      </div>
                      <span
                        className={`onboard-badge ${
                          issue.fatal ? "is-fatal" : "is-warn"
                        }`}
                      >
                        {issue.fatal ? "ERR" : "WARN"}
                      </span>
                    </div>
                  ))
                )}
              </div>

              <div className="onboard-btn-row">
                {view.engine.platform === "macos" && (
                  <>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={() => onOpenPermissionSettings("microphone")}
                    >
                      <span>{s.micPermissionBtn}</span>
                    </button>
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={() =>
                        onOpenPermissionSettings("screen_recording")
                      }
                    >
                      <span>{s.screenPermissionBtn}</span>
                    </button>
                  </>
                )}
                <button
                  type="button"
                  className="btn btn--primary btn--compact"
                  onClick={onCheckPreflight}
                >
                  <span>{s.recheckBtn}</span>
                </button>
              </div>
            </>
          )}

          {step === 2 && (
            <>
              <span className="onboard-tag">{s.modelTag}</span>
              <h2 className="onboard-title">{s.modelTitle}</h2>
              <p className="onboard-copy">{s.modelCopy}</p>

              {download && (
                <div className="download-banner">
                  <div className="download-banner__head">
                    <span>{setS.downloading(download.item)}</span>
                    <span>
                      {formatStorageSize(download.received_bytes, lang)}
                      {download.total_bytes > 0
                        ? ` / ${formatStorageSize(download.total_bytes, lang)} (${downloadPercent}%)`
                        : ""}
                    </span>
                  </div>
                  <div
                    className="processing-progress"
                    role="progressbar"
                    aria-label={setS.downloading(download.item)}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={downloadPercent}
                  >
                    <div
                      className="processing-progress__fill"
                      style={{ width: `${downloadPercent}%` }}
                    />
                  </div>
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={onCancelDownload}
                  >
                    <span>{setS.cancelDownload}</span>
                  </button>
                </div>
              )}

              <div className="onboard-lang-row">
                <span className="onboard-check-row__sub">
                  {setS.asrEngineLabel}
                </span>
                <div className="onboard-lang-pills">
                  {(["whisper", "giga_am"] as AsrEngine[]).map((engineId) => (
                    <button
                      key={engineId}
                      type="button"
                      className={`btn btn--compact ${
                        activeEngine === engineId
                          ? "btn--primary"
                          : "btn--ghost"
                      }`}
                      onClick={() => selectEngine(engineId)}
                    >
                      <span>{setS.asrEngines[engineId]}</span>
                    </button>
                  ))}
                </div>
              </div>

              <div className="model-grid">
                {visibleModels.map((m) => {
                  const installed = view.engine.installed_models.includes(m.id);
                  const selected = view.settings.model_id === m.id;
                  const isDownloadingThis =
                    download !== null && download.item === m.name;
                  return (
                    <div
                      key={m.id}
                      className={`model-card ${selected ? "is-selected" : ""}`}
                    >
                      <div className="model-card__info">
                        <strong className="model-card__title">
                          <span>{m.name}</span>
                          <span className="model-size-badge">
                            {m.sizeMb} {setS.modelMb}
                          </span>
                          {m.badge && (
                            <span className="model-tag">{m.badge}</span>
                          )}
                        </strong>
                        <span className="model-card__desc">
                          {setS.modelSummary[m.id]}
                        </span>
                      </div>
                      <div className="model-card__actions">
                        {installed ? (
                          selected ? (
                            <span className="model-active-badge">
                              <IconCheck />
                              <span>{setS.activeBadge}</span>
                            </span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact model-select-btn"
                              onClick={() =>
                                updateSettingsField({ model_id: m.id })
                              }
                            >
                              <span>{setS.selectBtn}</span>
                            </button>
                          )
                        ) : (
                          <button
                            type="button"
                            className="btn btn--primary btn--compact"
                            disabled={pendingDownload || download !== null}
                            onClick={() => onDownloadModel(m.id)}
                          >
                            <span>
                              {isDownloadingThis
                                ? `${setS.downloadingInline}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                                : setS.downloadBtn}
                            </span>
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </>
          )}

          {step === 3 && (
            <>
              <span className="onboard-tag">{s.doneTag}</span>
              <h2 className="onboard-title">{s.doneTitle}</h2>
              <p className="onboard-copy">
                {readyForAsr ? s.doneCopy : s.doneNeedsSetup}
              </p>

              <div className="onboard-list">
                <div className="onboard-check-row">
                  <div className="onboard-check-row__title">
                    {s.doneEngineLabel}
                  </div>
                  <span
                    className={`onboard-badge ${
                      view.engine.server_found ? "is-ok" : "is-warn"
                    }`}
                  >
                    {engineBadgeLabel(view)}
                  </span>
                </div>

                <div className="onboard-check-row">
                  <div className="onboard-check-row__title">
                    {s.doneModelLabel}
                  </div>
                  <span
                    className={`onboard-badge ${
                      view.engine.active_model_installed ? "is-ok" : "is-warn"
                    }`}
                  >
                    {activeModel.name}
                  </span>
                </div>

                <div className="onboard-check-row">
                  <div className="onboard-check-row__title">
                    {s.doneModeLabel}
                  </div>
                  <div className="onboard-lang-pills">
                    {(["live", "post_call"] as TranscriptionMode[]).map(
                      (mode) => (
                        <button
                          key={mode}
                          type="button"
                          className={`btn btn--compact ${
                            view.settings.transcription_mode === mode
                              ? "btn--primary"
                              : "btn--ghost"
                          }`}
                          onClick={() =>
                            updateSettingsField({ transcription_mode: mode })
                          }
                        >
                          <span>
                            {mode === "live" ? "Live" : "Post-call"}
                          </span>
                        </button>
                      ),
                    )}
                  </div>
                </div>
              </div>
            </>
          )}
          </div>
        </div>
      </div>

      <footer className="onboard-footer">
        <button
          type="button"
          className="btn btn--ghost"
          disabled={step === 0}
          onClick={() => goToStep(step - 1)}
        >
          <span>{s.back}</span>
        </button>

        <div className="onboard-footer__actions">
          {step < 3 ? (
            <button
              type="button"
              className="btn btn--primary"
              onClick={() => goToStep(step + 1)}
            >
              <span>{s.next}</span>
            </button>
          ) : (
            <>
              <button
                type="button"
                className="btn btn--ghost"
                onClick={onComplete}
              >
                <span>{s.finish}</span>
              </button>
              <button
                type="button"
                className="btn btn--primary btn--with-icon"
                disabled={pending}
                onClick={onStartRecording}
              >
                <span className="btn__icon btn__icon--rec" aria-hidden="true">
                  <IconRecordDot />
                </span>
                <span>{s.startFirstRecording}</span>
              </button>
            </>
          )}
        </div>
      </footer>
    </section>
  );
}
