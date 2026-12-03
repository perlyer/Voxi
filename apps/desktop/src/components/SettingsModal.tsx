import { useEffect, useState } from "react";

import { getStrings } from "../i18n";
import {
  formatStorageSize,
  WHISPER_MODELS,
  type AppSettings,
  type BackendMode,
  type DesktopViewState,
  type ModelId,
  type TranscriptionMode,
  type WindowsEngineKind,
} from "../model";
import { IconCheck, IconClose } from "./icons";

export interface SettingsModalProps {
  view: DesktopViewState;
  pendingDownload: boolean;
  onClose: () => void;
  onSaveSettings: (settings: AppSettings) => Promise<void>;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onCancelDownload: () => void;
  onCheckPreflight: () => void;
  onCopyDiagnostics: () => void;
}

export function SettingsModal({
  view,
  pendingDownload,
  onClose,
  onSaveSettings,
  onDownloadModel,
  onDownloadEngine,
  onCancelDownload,
  onCheckPreflight,
  onCopyDiagnostics,
}: SettingsModalProps) {
  const [draft, setDraft] = useState<AppSettings>(view.settings);
  const [vocabText, setVocabText] = useState(
    view.settings.custom_vocabulary.join(", "),
  );

  const lang = view.settings.ui_language;
  const s = getStrings(lang).settings;
  const languages = [
    { code: "auto", label: s.autoDetect },
    { code: "ru", label: "Русский" },
    { code: "en", label: "English" },
    { code: "uk", label: "Українська" },
    { code: "de", label: "Deutsch" },
    { code: "es", label: "Español" },
    { code: "fr", label: "Français" },
  ];

  const download = view.engine.download_progress;
  const downloadPercent =
    download && download.total_bytes > 0
      ? Math.min(
          100,
          Math.round((download.received_bytes / download.total_bytes) * 100),
        )
      : 0;

  const saveAndClose = async () => {
    const custom_vocabulary = vocabText
      .split(/[\n,;]+/)
      .map((item) => item.trim())
      .filter((item) => item.length > 0);
    await onSaveSettings({
      ...draft,
      custom_binary_path: draft.custom_binary_path?.trim() || null,
      custom_vocabulary,
    });
    onClose();
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  const backendOptions: Array<{ value: BackendMode; label: string }> =
    view.engine.platform === "macos"
      ? [
          { value: "auto", label: s.backendAutoMac },
          { value: "metal", label: s.backendMetal },
          { value: "cpu", label: s.backendCpu },
        ]
      : [
          { value: "auto", label: s.backendAutoOther },
          { value: "cuda", label: s.backendCuda },
          { value: "cpu", label: s.backendCpu },
        ];

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={s.dialogLabel}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card">
        <header className="modal-header">
          <h2>{s.title}</h2>
          <button
            type="button"
            className="modal-close-btn"
            aria-label={s.closeLabel}
            title={s.closeTitle}
            onClick={onClose}
          >
            <IconClose />
          </button>
        </header>

        <div className="modal-body">
          {download && (
            <div className="download-banner">
              <div className="download-banner__head">
                <span>{s.downloading(download.item)}</span>
                <span>
                  {formatStorageSize(download.received_bytes, lang)}
                  {download.total_bytes > 0
                    ? ` / ${formatStorageSize(download.total_bytes, lang)} (${downloadPercent}%)`
                    : ""}
                </span>
              </div>
              <div className="processing-progress">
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
                {s.cancelDownload}
              </button>
            </div>
          )}

          <section className="settings-section">
            <h3>{s.engineHeading}</h3>
            <p className="settings-note">
              {view.engine.server_found
                ? s.engineFound(view.engine.server_path)
                : s.engineNotFound}
            </p>
            {view.engine.preflight_issues.map((issue) => (
              <p
                key={issue.id}
                className={`settings-issue ${issue.fatal ? "is-fatal" : ""}`}
              >
                {issue.message}
              </p>
            ))}

            {view.engine.can_auto_download_engine && (
              <div className="settings-row">
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  disabled={pendingDownload || download !== null}
                  onClick={() => onDownloadEngine("cpu")}
                >
                  {s.downloadCpu}
                </button>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  disabled={pendingDownload || download !== null}
                  onClick={() => onDownloadEngine("cuda")}
                >
                  {s.downloadCuda}
                </button>
              </div>
            )}

            <label className="settings-field">
              <span>{s.customPathLabel}</span>
              <input
                type="text"
                placeholder={
                  view.engine.platform === "macos"
                    ? "/opt/homebrew/bin/whisper-server"
                    : s.customPathPlaceholderAuto
                }
                value={draft.custom_binary_path ?? ""}
                onChange={(e) =>
                  setDraft({ ...draft, custom_binary_path: e.target.value })
                }
              />
            </label>
          </section>

          <section className="settings-section">
            <h3>{s.modelHeading}</h3>
            <div className="model-grid">
              {WHISPER_MODELS.map((m) => {
                const installed = view.engine.installed_models.includes(m.id);
                const selected = draft.model_id === m.id;
                return (
                  <div
                    key={m.id}
                    className={`model-card ${selected ? "is-selected" : ""}`}
                  >
                    <div className="model-card__info">
                      <strong>
                        {m.name} · {m.sizeMb} {s.modelMb}
                      </strong>
                      <span>{s.modelSummary[m.id]}</span>
                    </div>
                    <div className="model-card__actions">
                      {installed ? (
                        selected ? (
                          <span className="model-active-badge">
                            <IconCheck />
                            <span>{s.activeBadge}</span>
                          </span>
                        ) : (
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact"
                            onClick={() => setDraft({ ...draft, model_id: m.id })}
                          >
                            {s.selectBtn}
                          </button>
                        )
                      ) : (
                        <button
                          type="button"
                          className="btn btn--primary btn--compact"
                          disabled={pendingDownload || download !== null}
                          onClick={() => onDownloadModel(m.id)}
                        >
                          {s.downloadBtn}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </section>

          <section className="settings-section settings-grid-2">
            <label className="settings-field">
              <span>{s.modeLabel}</span>
              <select
                value={draft.transcription_mode}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    transcription_mode: e.target.value as TranscriptionMode,
                  })
                }
              >
                <option value="live">{s.modeLive}</option>
                <option value="post_call">{s.modePostCall}</option>
              </select>
            </label>

            <label className="settings-field">
              <span>{s.languageLabel}</span>
              <select
                value={draft.language}
                onChange={(e) =>
                  setDraft({ ...draft, language: e.target.value })
                }
              >
                {languages.map((l) => (
                  <option key={l.code} value={l.code}>
                    {l.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="settings-field">
              <span>{s.backendLabel}</span>
              <select
                value={draft.backend}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    backend: e.target.value as BackendMode,
                  })
                }
              >
                {backendOptions.map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </label>
          </section>

          <section className="settings-section">
            <label className="settings-field">
              <span>{s.vocabLabel}</span>
              <input
                type="text"
                placeholder="Kubernetes, PostgreSQL, Tauri, TypeScript"
                value={vocabText}
                onChange={(e) => setVocabText(e.target.value)}
              />
            </label>
          </section>
        </div>

        <footer className="modal-footer modal-footer--split">
          <div className="modal-footer__tools">
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={onCheckPreflight}
            >
              {s.checkEnv}
            </button>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              title={s.diagnosticsTitle}
              onClick={onCopyDiagnostics}
            >
              {s.diagnostics}
            </button>
          </div>
          <button
            type="button"
            className="btn btn--primary"
            onClick={() => void saveAndClose()}
          >
            {s.save}
          </button>
        </footer>
      </div>
    </div>
  );
}
