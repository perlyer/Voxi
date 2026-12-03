import { useEffect, useRef, useState, type CSSProperties } from "react";

import {
  engineBadgeLabel,
  formatMmSs,
  formatRecordingDateTime,
  formatStorageSize,
  type DesktopViewState,
  type RecordingSummary,
} from "../model";
import { BrandMark } from "./BrandMark";

export interface LibrarySidebarProps {
  view: DesktopViewState;
  newRecordingPending: boolean;
  selectionLocked: boolean;
  onSelectRecording: (conversationId: string) => void;
  onRenameRecording: (conversationId: string, title: string | null) => void;
  onDeleteRecording: (conversationId: string) => void;
  onNewRecording: () => void;
  onOpenSettings: () => void;
}

function boundedTitle(value: string): string {
  return Array.from(value).slice(0, 200).join("");
}

export function LibrarySidebar({
  view,
  newRecordingPending,
  selectionLocked,
  onSelectRecording,
  onRenameRecording,
  onDeleteRecording,
  onNewRecording,
  onOpenSettings,
}: LibrarySidebarProps) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftTitle, setDraftTitle] = useState("");
  const [contextMenu, setContextMenu] = useState<{
    recording: RecordingSummary;
    x: number;
    y: number;
  } | null>(null);
  const [deleteArmed, setDeleteArmed] = useState(false);

  const renameInputRef = useRef<HTMLInputElement>(null);
  const contextMenuRef = useRef<HTMLDivElement>(null);

  const totalBytes = view.recordings.reduce(
    (sum, r) => sum + r.storage_bytes,
    0,
  );
  const readyForAsr =
    view.engine.server_found && view.engine.active_model_installed;

  useEffect(() => {
    if (editingId !== null) {
      renameInputRef.current?.focus();
      renameInputRef.current?.select();
    }
  }, [editingId]);

  useEffect(() => {
    if (contextMenu === null) {
      setDeleteArmed(false);
      return;
    }
    const close = (event: PointerEvent) => {
      if (
        event.target instanceof Node &&
        contextMenuRef.current?.contains(event.target)
      ) {
        return;
      }
      setContextMenu(null);
    };
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [contextMenu]);

  const beginRename = (recording: RecordingSummary) => {
    if (selectionLocked) return;
    setContextMenu(null);
    setDraftTitle(recording.title);
    setEditingId(recording.conversation_id);
  };

  const finishRename = (recording: RecordingSummary) => {
    const next = draftTitle.trim();
    if (next !== recording.title) {
      onRenameRecording(recording.conversation_id, next === "" ? null : next);
    }
    setEditingId(null);
  };

  return (
    <aside className="library-sidebar" aria-label="Библиотека записей">
      <header className="library-header">
        <div className="library-header__top">
          <div className="brand-lockup">
            <BrandMark className="brand-mark" />
            <p className="brand">Voxi</p>
          </div>
          <button
            type="button"
            className={`engine-pill engine-pill--compact ${readyForAsr ? "is-ready" : "is-setup"}`}
            onClick={onOpenSettings}
            title="Настройки Whisper"
          >
            <span className="status-dot" aria-hidden="true" />
            <span>{engineBadgeLabel(view)}</span>
          </button>
        </div>
        {totalBytes > 0 && (
          <p className="library-total">Всего {formatStorageSize(totalBytes)}</p>
        )}
      </header>

      <nav className="library-list" aria-label="Записи">
        {view.recordings.map((recording) => {
          const selected =
            recording.conversation_id === view.selected_conversation_id;
          const editing = recording.conversation_id === editingId;
          const meta = (
            <span className="library-card__meta">
              <span>{formatRecordingDateTime(recording.created_at_ms)}</span>
              <span>
                {`${formatMmSs(recording.duration_ms)} · ${formatStorageSize(recording.storage_bytes)}`}
              </span>
            </span>
          );

          if (editing) {
            return (
              <div
                key={recording.conversation_id}
                className="library-card library-card--editing"
                aria-current={selected ? "true" : undefined}
              >
                <input
                  ref={renameInputRef}
                  className="library-card__title-input"
                  aria-label={`Название записи ${recording.title}`}
                  value={draftTitle}
                  onChange={(e) => setDraftTitle(boundedTitle(e.currentTarget.value))}
                  onBlur={() => setEditingId(null)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      finishRename(recording);
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      setEditingId(null);
                    }
                  }}
                />
                {meta}
              </div>
            );
          }

          return (
            <button
              key={recording.conversation_id}
              type="button"
              className="library-card"
              aria-current={selected ? "true" : undefined}
              disabled={selectionLocked}
              onClick={() => onSelectRecording(recording.conversation_id)}
              onContextMenu={(e) => {
                e.preventDefault();
                if (selectionLocked) return;
                setDeleteArmed(false);
                setContextMenu({ recording, x: e.clientX, y: e.clientY });
              }}
            >
              <span className="library-card__title">{recording.title}</span>
              {meta}
            </button>
          );
        })}
      </nav>

      {contextMenu !== null && (
        <div
          ref={contextMenuRef}
          className="library-context-menu"
          role="menu"
          style={
            {
              "--context-menu-x": `${contextMenu.x}px`,
              "--context-menu-y": `${contextMenu.y}px`,
            } as CSSProperties
          }
        >
          {deleteArmed ? (
            <>
              <p className="library-context-menu__prompt">Удалить запись?</p>
              <button
                type="button"
                role="menuitem"
                className="library-context-menu__danger"
                onClick={() => {
                  const id = contextMenu.recording.conversation_id;
                  setContextMenu(null);
                  onDeleteRecording(id);
                }}
              >
                Удалить
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => setDeleteArmed(false)}
              >
                Отмена
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                role="menuitem"
                onClick={() => beginRename(contextMenu.recording)}
              >
                Переименовать
              </button>
              <button
                type="button"
                role="menuitem"
                className="library-context-menu__danger"
                onClick={() => setDeleteArmed(true)}
              >
                Удалить
              </button>
            </>
          )}
        </div>
      )}

      <div className="library-footer">
        <button
          type="button"
          className="btn btn--primary library-new-recording"
          onClick={onNewRecording}
          disabled={
            selectionLocked ||
            newRecordingPending ||
            view.recording !== null ||
            view.processing !== null
          }
        >
          Новая запись
        </button>
        <button
          type="button"
          className="btn btn--ghost library-settings-btn"
          onClick={onOpenSettings}
        >
          Настройки
        </button>
      </div>
    </aside>
  );
}
