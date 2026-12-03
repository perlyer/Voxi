import { useState } from "react";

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

const LANGUAGES = [
  { code: "auto", label: "Автоопределение" },
  { code: "ru", label: "Русский" },
  { code: "en", label: "English" },
  { code: "uk", label: "Українська" },
  { code: "de", label: "Deutsch" },
  { code: "es", label: "Español" },
  { code: "fr", label: "Français" },
];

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
      .map((s) => s.trim())
      .filter((s) => s.length > 0);
    await onSaveSettings({
      ...draft,
      custom_binary_path: draft.custom_binary_path?.trim() || null,
      custom_vocabulary,
    });
    onClose();
  };

  const backendOptions: Array<{ value: BackendMode; label: string }> =
    view.engine.platform === "macos"
      ? [
          { value: "auto", label: "Авто (Metal GPU)" },
          { value: "metal", label: "Apple Metal" },
          { value: "cpu", label: "Только CPU" },
        ]
      : [
          { value: "auto", label: "Авто (GPU если доступен)" },
          { value: "cuda", label: "NVIDIA CUDA" },
          { value: "cpu", label: "Только CPU" },
        ];

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Настройки Voxi"
    >
      <div className="modal-card">
        <header className="modal-header">
          <h2>Настройки локального Whisper</h2>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={onClose}
          >
            Закрыть
          </button>
        </header>

        <div className="modal-body">
          {download && (
            <div className="download-banner">
              <div className="download-banner__head">
                <span>Загрузка: {download.item}</span>
                <span>
                  {formatStorageSize(download.received_bytes)}
                  {download.total_bytes > 0
                    ? ` / ${formatStorageSize(download.total_bytes)} (${downloadPercent}%)`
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
                Отменить загрузку
              </button>
            </div>
          )}

          <section className="settings-section">
            <h3>1. Движок whisper.cpp</h3>
            <p className="settings-note">
              {view.engine.server_found
                ? `Найден: ${view.engine.server_path}`
                : "Сервер распознавания не найден."}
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
                  Скачать whisper.cpp CPU (9 МБ)
                </button>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  disabled={pendingDownload || download !== null}
                  onClick={() => onDownloadEngine("cuda")}
                >
                  Скачать whisper.cpp NVIDIA CUDA (685 МБ)
                </button>
              </div>
            )}

            <label className="settings-field">
              <span>Свой путь к whisper-server (опционально)</span>
              <input
                type="text"
                placeholder={
                  view.engine.platform === "macos"
                    ? "/opt/homebrew/bin/whisper-server"
                    : "Оставьте пустым для автопоиска"
                }
                value={draft.custom_binary_path ?? ""}
                onChange={(e) =>
                  setDraft({ ...draft, custom_binary_path: e.target.value })
                }
              />
            </label>
          </section>

          <section className="settings-section">
            <h3>2. Модель распознавания</h3>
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
                        {m.name} · {m.sizeMb} МБ
                      </strong>
                      <span>{m.summary}</span>
                    </div>
                    <div className="model-card__actions">
                      {installed ? (
                        <button
                          type="button"
                          className={`btn btn--compact ${selected ? "btn--primary" : "btn--ghost"}`}
                          onClick={() => setDraft({ ...draft, model_id: m.id })}
                        >
                          {selected ? "Выбрана" : "Выбрать"}
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="btn btn--primary btn--compact"
                          disabled={pendingDownload || download !== null}
                          onClick={() => onDownloadModel(m.id)}
                        >
                          Скачать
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
              <span>Режим транскрибации</span>
              <select
                value={draft.transcription_mode}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    transcription_mode: e.target.value as TranscriptionMode,
                  })
                }
              >
                <option value="live">
                  Во время звонка (Live — готово за 1–2 с)
                </option>
                <option value="post_call">
                  После звонка (минимум нагрузки)
                </option>
              </select>
            </label>

            <label className="settings-field">
              <span>Язык речи</span>
              <select
                value={draft.language}
                onChange={(e) =>
                  setDraft({ ...draft, language: e.target.value })
                }
              >
                {LANGUAGES.map((l) => (
                  <option key={l.code} value={l.code}>
                    {l.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="settings-field">
              <span>Ускорение (Backend)</span>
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
              <span>Словарь терминов (через запятую)</span>
              <input
                type="text"
                placeholder="Kubernetes, PostgreSQL, Tauri, TypeScript"
                value={vocabText}
                onChange={(e) => setVocabText(e.target.value)}
              />
            </label>
          </section>

          <section className="settings-section settings-row">
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={onCheckPreflight}
            >
              Проверить окружение
            </button>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={onCopyDiagnostics}
            >
              Скопировать отчёт диагностики
            </button>
          </section>
        </div>

        <footer className="modal-footer">
          <button
            type="button"
            className="btn btn--primary"
            onClick={() => void saveAndClose()}
          >
            Сохранить настройки
          </button>
        </footer>
      </div>
    </div>
  );
}
