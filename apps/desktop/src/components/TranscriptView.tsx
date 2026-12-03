import { useEffect, useState } from "react";

import type { PendingAction } from "../hooks/useDesktopState";
import { formatMmSs, type ResultPathKind, type TranscriptTurn } from "../model";
import { CopyPathMenu } from "./CopyPathMenu";
import { IconCheck } from "./icons";

export interface TranscriptViewProps {
  turns: readonly TranscriptTurn[];
  recordingTitle: string | null;
  recordingStatus: string | null;
  canTranscribe: boolean;
  pending: PendingAction;
  copyFlashKey: number;
  pathCopyFlashKey: number;
  onRenameRecording: (title: string | null) => void;
  onReTranscribe: () => void;
  onOpenSettings: () => void;
  onCopy: () => void;
  onCopyPath: (kind: ResultPathKind) => void;
  onOpenFolder: () => void;
}

function IconCopy() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect
        x="5.5"
        y="5.5"
        width="8"
        height="8"
        rx="1.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
        d="M10.5 5.5 V3.5 A1 1 0 0 0 9.5 2.5 H3.5 A1 1 0 0 0 2.5 3.5 V9.5 A1 1 0 0 0 3.5 10.5 H5.5"
      />
    </svg>
  );
}

function IconFinder() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
        d="M2.5 5.5 V12.5 A1 1 0 0 0 3.5 13.5 H12.5 A1 1 0 0 0 13.5 12.5 V5.5"
      />
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
        d="M2.5 5.5 L4.2 3.2 A1 1 0 0 1 5 2.5 H7.5 L8.5 4 H12.5 A1 1 0 0 1 13.5 5 V5.5"
      />
    </svg>
  );
}

export function TranscriptView({
  turns,
  recordingTitle,
  recordingStatus,
  canTranscribe,
  pending,
  copyFlashKey,
  pathCopyFlashKey,
  onRenameRecording,
  onReTranscribe,
  onOpenSettings,
  onCopy,
  onCopyPath,
  onOpenFolder,
}: TranscriptViewProps) {
  const [draftTitle, setDraftTitle] = useState(recordingTitle ?? "");
  const [query, setQuery] = useState("");
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    setDraftTitle(recordingTitle ?? "");
    setQuery("");
  }, [recordingTitle]);

  useEffect(() => {
    if (copyFlashKey <= 0) return;
    setCopied(true);
    const timer = window.setTimeout(() => setCopied(false), 1_600);
    return () => window.clearTimeout(timer);
  }, [copyFlashKey]);

  const titleDirty = draftTitle.trim() !== (recordingTitle ?? "");
  const saveTitle = () => {
    const title = draftTitle.trim();
    if (title === (recordingTitle ?? "")) return;
    onRenameRecording(title === "" ? null : title);
  };

  const normalizedQuery = query.trim().toLowerCase();
  const filteredTurns = normalizedQuery
    ? turns.filter(
        (t) =>
          t.text.toLowerCase().includes(normalizedQuery) ||
          t.speaker.toLowerCase().includes(normalizedQuery),
      )
    : turns;

  return (
    <section className="screen screen--transcript" aria-label="Расшифровка">
      <header className="transcript-header">
        <div className="transcript-title-row">
          <input
            className="transcript-title"
            aria-label="Название записи"
            placeholder="Название записи"
            value={draftTitle}
            onChange={(event) =>
              setDraftTitle(
                Array.from(event.currentTarget.value).slice(0, 200).join(""),
              )
            }
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                saveTitle();
              } else if (event.key === "Escape") {
                event.preventDefault();
                setDraftTitle(recordingTitle ?? "");
                event.currentTarget.blur();
              }
            }}
          />
          {titleDirty && (
            <button
              type="button"
              className="transcript-title-save"
              aria-label="Сохранить название"
              disabled={pending === "rename_recording"}
              onMouseDown={(e) => e.preventDefault()}
              onClick={saveTitle}
            >
              <IconCheck />
            </button>
          )}
        </div>
        <div className="transcript-toolbar" role="toolbar" aria-label="Действия с диалогом">
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={canTranscribe ? onReTranscribe : onOpenSettings}
            disabled={pending === "re_transcribe"}
            title={
              canTranscribe
                ? "Распознать текущей моделью Whisper"
                : "Настроить Whisper для расшифровки"
            }
          >
            {recordingStatus === "recorded" || turns.length === 0
              ? "Расшифровать"
              : "Перетранскрибировать"}
          </button>
          <button
            type="button"
            className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
            aria-label={copied ? "Скопировано" : "Скопировать диалог"}
            title={copied ? "Скопировано" : "Скопировать Markdown"}
            onClick={onCopy}
            disabled={pending === "copy" || turns.length === 0}
          >
            <span className="transcript-icon-swap" aria-hidden="true">
              <span className="transcript-icon-swap__copy">
                <IconCopy />
              </span>
              <span className="transcript-icon-swap__check">
                <IconCheck />
              </span>
            </span>
          </button>
          <CopyPathMenu
            disabled={pending !== null}
            flashKey={pathCopyFlashKey}
            onSelect={onCopyPath}
          />
          <button
            type="button"
            className="transcript-icon-btn"
            aria-label="Открыть папку записи"
            title="Открыть папку записи"
            onClick={onOpenFolder}
            disabled={pending === "open_folder"}
          >
            <IconFinder />
          </button>
        </div>
      </header>

      {turns.length > 0 && (
        <div className="transcript-search">
          <input
            type="search"
            className="transcript-search__input"
            placeholder="Поиск по расшифровке…"
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
          />
        </div>
      )}

      <div className="transcript-panel">
        {turns.length === 0 ? (
          <div className="transcript-empty">
            <p>
              {recordingStatus === "recorded"
                ? "Аудиодорожки сохранены локально. Настройте Whisper и нажмите «Расшифровать»."
                : "Речь не обнаружена или расшифровка ещё не выполнялась."}
            </p>
            <button
              type="button"
              className="btn btn--primary"
              onClick={canTranscribe ? onReTranscribe : onOpenSettings}
            >
              {canTranscribe ? "Расшифровать сейчас" : "Настроить Whisper"}
            </button>
          </div>
        ) : filteredTurns.length === 0 ? (
          <p className="transcript-empty">Ничего не найдено по запросу «{query}».</p>
        ) : (
          <ol className="transcript-list">
            {filteredTurns.map((turn, index) => (
              <li key={`${turn.start_ms}-${turn.end_ms}-${index}`}>
                <div className="turn-meta">
                  <span className="turn-time">
                    {formatMmSs(turn.start_ms)}–{formatMmSs(turn.end_ms)}
                  </span>
                  <strong className="turn-speaker">{turn.speaker}</strong>
                </div>
                <p className="turn-text">{turn.text}</p>
              </li>
            ))}
          </ol>
        )}
      </div>
    </section>
  );
}
