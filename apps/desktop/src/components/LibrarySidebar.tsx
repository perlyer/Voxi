import { useEffect, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";

import { getStrings } from "../i18n";
import {
  ASR_MODELS,
  engineBadgeLabel,
  formatMmSs,
  formatRecordingDateTime,
  formatStorageSize,
  type AppSettings,
  type DesktopViewState,
  type RecordingSummary,
  type SidebarView,
} from "../model";
import { BrandMark } from "./BrandMark";
import {
  IconCheck,
  IconChevronRight,
  IconClose,
  IconGraph,
  IconList,
  IconOpenAi,
  IconRecordDot,
  IconSber,
  IconSearch,
  IconSettings,
  IconSparkles,
} from "./icons";
import type { SettingsCategory } from "./SettingsModal";

export interface LibrarySidebarProps {
  view: DesktopViewState;
  activeView: SidebarView;
  newRecordingPending: boolean;
  selectionLocked: boolean;
  onChangeView: (view: SidebarView) => void;
  onToggleAsk: () => void;
  onSelectRecording: (conversationId: string) => void;
  onRenameRecording: (conversationId: string, title: string | null) => void;
  onDeleteRecording: (conversationId: string) => void;
  onNewRecording: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
  onUpdateSettings: (settings: AppSettings) => Promise<void>;
}

function boundedTitle(value: string): string {
  return Array.from(value).slice(0, 200).join("");
}

export function LibrarySidebar({
  view,
  activeView,
  newRecordingPending,
  selectionLocked,
  onChangeView,
  onToggleAsk,
  onSelectRecording,
  onRenameRecording,
  onDeleteRecording,
  onNewRecording,
  onOpenSettings,
  onUpdateSettings,
}: LibrarySidebarProps) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftTitle, setDraftTitle] = useState("");
  const [asrMenuOpen, setAsrMenuOpen] = useState(false);
  const [asrMenuCoords, setAsrMenuCoords] = useState<{
    top: number;
    left: number;
    width: number;
  } | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    recording: RecordingSummary;
    x: number;
    y: number;
  } | null>(null);
  const [deleteArmed, setDeleteArmed] = useState(false);
  const [sidebarQuery, setSidebarQuery] = useState("");

  const renameInputRef = useRef<HTMLInputElement>(null);
  const contextMenuRef = useRef<HTMLDivElement>(null);
  const asrTriggerRef = useRef<HTMLButtonElement>(null);
  const asrMenuRef = useRef<HTMLDivElement>(null);

  const installedAsrModels = ASR_MODELS.filter((m) =>
    view.engine.installed_models.includes(m.id),
  );
  const activeEngine = view.settings.asr_engine ?? "whisper";

  const totalBytes = view.recordings.reduce(
    (sum, r) => sum + r.storage_bytes,
    0,
  );
  const readyForAsr =
    view.engine.server_found && view.engine.active_model_installed;
  const normalizedSidebarQuery = sidebarQuery.trim().toLowerCase();
  const visibleRecordings = normalizedSidebarQuery
    ? view.recordings.filter((r) =>
        r.title.toLowerCase().includes(normalizedSidebarQuery),
      )
    : view.recordings;
  const lang = view.settings.ui_language;
  const s = getStrings(lang).sidebar;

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

  useEffect(() => {
    if (!asrMenuOpen) return;
    const updatePosition = () => {
      const el = asrTriggerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const viewportMax = Math.max(180, window.innerWidth - 16);
      const width = Math.min(viewportMax, Math.max(rect.width, 256));
      const left = Math.max(
        8,
        Math.min(rect.left, window.innerWidth - width - 8),
      );
      setAsrMenuCoords({
        top: rect.bottom + 6,
        left,
        width,
      });
    };
    updatePosition();

    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        asrTriggerRef.current?.contains(target) ||
        asrMenuRef.current?.contains(target)
      ) {
        return;
      }
      setAsrMenuOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setAsrMenuOpen(false);
        asrTriggerRef.current?.focus();
      }
    };

    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", updatePosition);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", updatePosition);
    };
  }, [asrMenuOpen]);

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
    <aside className="library-sidebar" aria-label={s.sidebarLabel}>
      <header className="library-header">
        <div className="library-header__top">
          <div className="brand-lockup">
            <BrandMark
              className="brand-mark"
              mood={
                view.stage === "recording"
                  ? "recording"
                  : view.stage === "processing"
                    ? "processing"
                    : "idle"
              }
            />
            <p className="brand">Voxi</p>
          </div>
          {totalBytes > 0 && (
            <span className="library-total">{formatStorageSize(totalBytes, lang)}</span>
          )}
        </div>
        <button
          ref={asrTriggerRef}
          type="button"
          className={`engine-pill engine-pill--sidebar ${readyForAsr ? "is-ready" : "is-setup"}${
            asrMenuOpen ? " is-open" : ""
          }`}
          aria-haspopup="menu"
          aria-expanded={asrMenuOpen}
          aria-label={s.asrMenuLabel}
          onClick={() => setAsrMenuOpen((open) => !open)}
          title={s.asrMenuLabel}
        >
          <span className="engine-pill__label">
            <span className="engine-pill__icon" aria-hidden="true">
              {activeEngine === "giga_am" ? <IconSber /> : <IconOpenAi />}
            </span>
            <span>{engineBadgeLabel(view)}</span>
          </span>
          <span className="engine-pill__chevron" aria-hidden="true">
            <IconChevronRight />
          </span>
        </button>

        {asrMenuOpen &&
          asrMenuCoords &&
          createPortal(
            <div
              ref={asrMenuRef}
              className="quick-menu"
              role="menu"
              aria-label={s.asrMenuLabel}
              style={
                {
                  "--quick-menu-top": `${asrMenuCoords.top}px`,
                  "--quick-menu-left": `${asrMenuCoords.left}px`,
                  "--quick-menu-width": `${asrMenuCoords.width}px`,
                } as CSSProperties
              }
            >
              <div className="quick-menu__header">
                <span>{s.asrMenuLabel}</span>
              </div>
              {installedAsrModels.length === 0 ? (
                <div className="quick-menu__empty">{s.asrMenuEmpty}</div>
              ) : (
                <div className="quick-menu__list">
                  {installedAsrModels.map((model) => {
                    const active =
                      activeEngine === model.engine &&
                      view.settings.model_id === model.id;
                    return (
                      <button
                        key={model.id}
                        type="button"
                        role="menuitemradio"
                        aria-checked={active}
                        disabled={selectionLocked}
                        className={`quick-menu__item${active ? " is-selected" : ""}`}
                        title={model.name}
                        onClick={() => {
                          setAsrMenuOpen(false);
                          void onUpdateSettings({
                            ...view.settings,
                            asr_engine: model.engine,
                            model_id: model.id,
                          });
                        }}
                      >
                        <span className="quick-menu__item-icon" aria-hidden="true">
                          {model.engine === "giga_am" ? (
                            <IconSber />
                          ) : (
                            <IconOpenAi />
                          )}
                        </span>
                        <span className="quick-menu__item-label">
                          {model.name}
                        </span>
                        <span className="quick-menu__item-meta">
                          {model.badge ?? `${model.sizeMb} MB`}
                        </span>
                        {active && (
                          <span className="quick-menu__check" aria-hidden="true">
                            <IconCheck />
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
              <div className="quick-menu__divider" />
              <button
                type="button"
                role="menuitem"
                className="quick-menu__action"
                onClick={() => {
                  setAsrMenuOpen(false);
                  onOpenSettings("speech");
                }}
              >
                <IconSettings />
                <span>{s.asrOpenSettings}</span>
              </button>
            </div>,
            document.body,
          )}
        <div className="library-mode-switch" role="tablist" aria-label={s.sidebarLabel}>
          <button
            type="button"
            role="tab"
            aria-selected={activeView === "library"}
            className={`library-mode-btn${activeView === "library" ? " is-active" : ""}`}
            disabled={selectionLocked}
            onClick={() => onChangeView("library")}
          >
            <IconList />
            <span>{s.viewRecordings}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeView === "graph"}
            className={`library-mode-btn${activeView === "graph" ? " is-active" : ""}`}
            disabled={selectionLocked}
            onClick={() => onChangeView("graph")}
          >
            <IconGraph />
            <span>{s.viewGraph}</span>
          </button>
        </div>
      </header>

      {view.recordings.length > 0 && (
        <div className="library-search">
          <span className="library-search__icon" aria-hidden="true">
            <IconSearch />
          </span>
          <input
            type="search"
            className="library-search__input"
            aria-label={s.searchPlaceholder}
            placeholder={s.searchPlaceholder}
            value={sidebarQuery}
            onChange={(e) => setSidebarQuery(e.currentTarget.value)}
          />
          {sidebarQuery.length > 0 && (
            <button
              type="button"
              className="library-search__clear"
              aria-label={s.clearSearch}
              onClick={() => setSidebarQuery("")}
            >
              <IconClose />
            </button>
          )}
        </div>
      )}

      <nav className="library-list" aria-label={s.recordingsLabel}>
        {visibleRecordings.length === 0 && normalizedSidebarQuery.length > 0 ? (
          <p className="library-empty-filter">{s.noSearchMatches}</p>
        ) : (
          visibleRecordings.map((recording) => {
          const selected =
            activeView === "library" &&
            recording.conversation_id === view.selected_conversation_id;
          const editing = recording.conversation_id === editingId;
          const meta = (
            <span className="library-card__meta">
              <span>{formatRecordingDateTime(recording.created_at_ms, lang)}</span>
              <span>
                {`${formatMmSs(recording.duration_ms)} · ${formatStorageSize(recording.storage_bytes, lang)}`}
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
                  aria-label={s.renameInputLabel(recording.title)}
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
                const x = Math.max(8, Math.min(e.clientX, window.innerWidth - 184));
                const y = Math.max(8, Math.min(e.clientY, window.innerHeight - 132));
                setContextMenu({ recording, x, y });
              }}
            >
              <span className="library-card__title-row">
                <span className="library-card__title">{recording.title}</span>
                {recording.has_analysis && (
                  <span
                    className="library-card__ai-badge"
                    title={s.aiAnalyzedBadge}
                    aria-label={s.aiAnalyzedBadge}
                  >
                    <IconSparkles />
                  </span>
                )}
              </span>
              {meta}
            </button>
          );
        })
        )}
      </nav>

      {contextMenu !== null &&
        createPortal(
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
                <p className="library-context-menu__prompt">{s.deletePrompt}</p>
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
                  {s.deleteBtn}
                </button>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => setDeleteArmed(false)}
                >
                  {s.cancelBtn}
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => beginRename(contextMenu.recording)}
                >
                  {s.renameBtn}
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className="library-context-menu__danger"
                  onClick={() => setDeleteArmed(true)}
                >
                  {s.deleteBtn}
                </button>
              </>
            )}
          </div>,
          document.body,
        )}

      <div className="library-footer">
        <button
          type="button"
          className="btn btn--primary btn--with-icon library-new-recording"
          onClick={onNewRecording}
          disabled={
            selectionLocked ||
            newRecordingPending ||
            view.recording !== null ||
            view.processing !== null
          }
        >
          <span className="btn__icon btn__icon--rec" aria-hidden="true">
            <IconRecordDot />
          </span>
          <span>{s.newRecording}</span>
        </button>
        <div className="library-footer__row">
          <button
            type="button"
            className={`btn btn--ghost btn--with-icon library-ask-btn${
              activeView === "ask" ? " is-active" : ""
            }`}
            aria-pressed={activeView === "ask"}
            disabled={selectionLocked}
            onClick={onToggleAsk}
          >
            <span className="btn__icon" aria-hidden="true">
              <IconSparkles />
            </span>
            <span>{s.askVoxi}</span>
          </button>
          <button
            type="button"
            className="btn btn--ghost btn--subtle btn--with-icon library-settings-icon-btn"
            aria-label={s.settings}
            title={s.settings}
            onClick={() => onOpenSettings("speech")}
          >
            <span className="btn__icon" aria-hidden="true">
              <IconSettings />
            </span>
          </button>
        </div>
      </div>
    </aside>
  );
}
