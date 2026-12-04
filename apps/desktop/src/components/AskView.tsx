import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
import { createPortal } from "react-dom";

import { askVoxi, testAiConnection } from "../api";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  type AppSettings,
  type AskCitation,
  type AskHistoryTurn,
  type DesktopViewState,
} from "../model";
import {
  IconCheck,
  IconChevronRight,
  IconClose,
  IconPlay,
  IconRefresh,
  IconSend,
  IconSettings,
  IconSparkles,
} from "./icons";
import { findAiPreset } from "./SettingsModal";

interface ChatEntry {
  id: string;
  role: "user" | "assistant";
  content: string;
  citations?: AskCitation[];
  model?: string;
}

export interface AskViewProps {
  view: DesktopViewState;
  aiConfigured: boolean;
  initialScope?: "all" | "current";
  onOpenSettings: () => void;
  onUpdateSettings: (settings: AppSettings) => Promise<void>;
  onOpenCitation: (conversationId: string, timestampMs: number) => void;
  onClose?: () => void;
}

export function AskView({
  view,
  aiConfigured,
  initialScope = "all",
  onOpenSettings,
  onUpdateSettings,
  onOpenCitation,
  onClose,
}: AskViewProps) {
  const lang = view.settings.ui_language;
  const s = getStrings(lang).ask;
  const selectedRec = view.recordings.find(
    (r) => r.conversation_id === view.selected_conversation_id,
  );

  const [scopeMode, setScopeMode] = useState<"all" | "current">(
    initialScope === "current" && selectedRec ? "current" : "all",
  );
  useEffect(() => {
    setScopeMode(initialScope === "current" && selectedRec ? "current" : "all");
  }, [initialScope, selectedRec?.conversation_id]);
  const [messages, setMessages] = useState<ChatEntry[]>([]);
  const [draft, setDraft] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [modelMenuCoords, setModelMenuCoords] = useState<{
    bottom: number;
    left: number;
    width: number;
  } | null>(null);
  const [liveModels, setLiveModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);

  const scrollRef = useRef<HTMLDivElement>(null);
  const modelTriggerRef = useRef<HTMLButtonElement>(null);
  const modelMenuRef = useRef<HTMLDivElement>(null);
  const loadedProviderKeyRef = useRef<string | null>(null);

  const activePreset = useMemo(
    () => findAiPreset(view.settings.ai.provider, view.settings.ai.base_url),
    [view.settings.ai.provider, view.settings.ai.base_url],
  );

  const candidateModels = useMemo(() => {
    const seen = new Set<string>();
    const list: string[] = [];
    const push = (raw: string | undefined) => {
      const val = raw?.trim() ?? "";
      if (!val || seen.has(val)) return;
      seen.add(val);
      list.push(val);
    };
    for (const m of liveModels) push(m);
    push(view.settings.ai.model);
    if (activePreset) {
      for (const m of activePreset.recommendedModels) push(m);
    }
    return list;
  }, [liveModels, view.settings.ai.model, activePreset]);

  useEffect(() => {
    setLiveModels([]);
    loadedProviderKeyRef.current = null;
  }, [view.settings.ai.provider, view.settings.ai.base_url]);

  useEffect(() => {
    if (!modelMenuOpen) return;
    const updatePosition = () => {
      const el = modelTriggerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const viewportMax = Math.max(180, window.innerWidth - 16);
      const width = Math.min(viewportMax, Math.max(rect.width, 280));
      const left = Math.max(
        8,
        Math.min(rect.left, window.innerWidth - width - 8),
      );
      setModelMenuCoords({
        bottom: window.innerHeight - rect.top + 8,
        left,
        width,
      });
    };
    updatePosition();

    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        modelTriggerRef.current?.contains(target) ||
        modelMenuRef.current?.contains(target)
      ) {
        return;
      }
      setModelMenuOpen(false);
    };
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        setModelMenuOpen(false);
        modelTriggerRef.current?.focus();
      }
    };

    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", updatePosition);

    let cancelled = false;
    const key = `${view.settings.ai.provider}:${view.settings.ai.base_url}`;
    if (aiConfigured && loadedProviderKeyRef.current !== key) {
      loadedProviderKeyRef.current = key;
      setLoadingModels(true);
      void testAiConnection(view.settings.ai)
        .then((res) => {
          if (!cancelled && res.ok && res.models.length > 0) {
            setLiveModels(res.models);
          }
        })
        .catch(() => {})
        .finally(() => {
          if (!cancelled) setLoadingModels(false);
        });
    }

    return () => {
      cancelled = true;
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", updatePosition);
    };
  }, [modelMenuOpen, aiConfigured, view.settings.ai]);

  useEffect(() => {
    if (scopeMode === "current" && !selectedRec) {
      setScopeMode("all");
    }
  }, [scopeMode, selectedRec]);

  useEffect(() => {
    if (scrollRef.current) {
      scrollRef.current.scrollTop = scrollRef.current.scrollHeight;
    }
  }, [messages, loading]);

  const sendQuestion = async (rawText: string) => {
    const question = rawText.trim();
    if (!question || loading) return;

    const history: AskHistoryTurn[] = messages.map((m) => ({
      role: m.role,
      content: m.content,
    }));
    const userMsg: ChatEntry = {
      id: `u-${Date.now()}-${Math.random()}`,
      role: "user",
      content: question,
    };

    setMessages((prev) => [...prev, userMsg]);
    setDraft("");
    setError(null);
    setLoading(true);

    try {
      const scopeId =
        scopeMode === "current" && selectedRec
          ? selectedRec.conversation_id
          : null;
      const reply = await askVoxi(question, scopeId, history);
      setMessages((prev) => [
        ...prev,
        {
          id: `a-${Date.now()}-${Math.random()}`,
          role: "assistant",
          content: reply.answer,
          citations: reply.citations,
          model: reply.model,
        },
      ]);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void sendQuestion(draft);
    }
  };

  return (
    <section className="screen ask-view" aria-label={s.screenLabel}>
      <header className="ask-view__head">
        <div>
          <h1 className="ask-view__title">{s.title}</h1>
          <p className="ask-view__subtitle">{s.subtitle}</p>
        </div>

        <div className="ask-view__controls">
          <div className="ask-scope-group" role="group" aria-label={s.title}>
            <button
              type="button"
              aria-pressed={scopeMode === "all"}
              className={`pill-btn pill-btn--sm${scopeMode === "all" ? " is-active" : ""}`}
              onClick={() => setScopeMode("all")}
            >
              {s.scopeAll(view.recordings.length)}
            </button>
            {selectedRec && (
              <button
                type="button"
                aria-pressed={scopeMode === "current"}
                className={`pill-btn pill-btn--sm${
                  scopeMode === "current" ? " is-active" : ""
                }`}
                onClick={() => setScopeMode("current")}
              >
                {s.scopeCurrent(selectedRec.title)}
              </button>
            )}
          </div>

          {messages.length > 0 && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() => {
                setMessages([]);
                setError(null);
              }}
            >
              <IconRefresh />
              <span>{s.newChat}</span>
            </button>
          )}
          {onClose && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              aria-label={s.close}
              title={s.close}
              onClick={onClose}
            >
              <IconClose />
            </button>
          )}
        </div>
      </header>

      {!aiConfigured && (
        <div className="ask-setup-banner" role="status">
          <p>{s.setupAiPrompt}</p>
          <button
            type="button"
            className="btn btn--primary btn--compact"
            onClick={onOpenSettings}
          >
            <IconSparkles />
            <span>{s.setupAiBtn}</span>
          </button>
        </div>
      )}

      <div ref={scrollRef} className="ask-messages">
        {messages.length === 0 ? (
          <div className="ask-empty">
            <p className="ask-empty__title">{s.emptyTitle}</p>
            <div className="ask-suggestions">
              {s.emptySuggestions.map((prompt) => (
                <button
                  key={prompt}
                  type="button"
                  className="ask-suggestion-chip"
                  disabled={!aiConfigured || loading || view.recordings.length === 0}
                  onClick={() => void sendQuestion(prompt)}
                >
                  {prompt}
                </button>
              ))}
            </div>
          </div>
        ) : (
          messages.map((msg) => (
            <article
              key={msg.id}
              className={`ask-msg ask-msg--${msg.role}`}
            >
              <p className="ask-msg__text">{msg.content}</p>
              {msg.citations && msg.citations.length > 0 && (
                <div className="ask-citations">
                  <span className="ask-citations__label">
                    {s.citationsHeading}
                  </span>
                  <div className="ask-citations__list">
                    {msg.citations.map((cit, idx) => (
                      <button
                        key={`${cit.conversation_id}-${cit.timestamp_ms}-${idx}`}
                        type="button"
                        className="ask-citation-btn"
                        onClick={() =>
                          onOpenCitation(cit.conversation_id, cit.timestamp_ms)
                        }
                      >
                        <span className="ask-citation-btn__top">
                          <IconPlay />
                          <strong>{cit.title}</strong>
                          <code>{formatMmSs(cit.timestamp_ms)}</code>
                        </span>
                        {cit.quote && (
                          <span className="ask-citation-btn__quote">
                            {cit.quote}
                          </span>
                        )}
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </article>
          ))
        )}

        {loading && (
          <div className="ask-thinking" role="status">
            <span className="status-dot status-dot--live" aria-hidden="true" />
            <span>{s.thinking}</span>
          </div>
        )}

        {error && (
          <div className="ask-error" role="alert">
            {error}
          </div>
        )}
      </div>

      <form
        className="ask-composer"
        onSubmit={(e) => {
          e.preventDefault();
          void sendQuestion(draft);
        }}
      >
        <textarea
          rows={2}
          className="ask-composer__input"
          placeholder={s.placeholder}
          value={draft}
          disabled={!aiConfigured || loading || view.recordings.length === 0}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={handleKeyDown}
        />
        <div className="ask-composer__bar">
          <button
            ref={modelTriggerRef}
            type="button"
            className={`ask-composer__model${modelMenuOpen ? " is-open" : ""}`}
            aria-haspopup="menu"
            aria-expanded={modelMenuOpen}
            aria-label={s.modelMenuLabel}
            onClick={() => setModelMenuOpen((open) => !open)}
          >
            <span className="ask-composer__model-icon" aria-hidden="true">
              {activePreset?.icon ?? <IconSparkles />}
            </span>
            <span>
              {aiConfigured && view.settings.ai.model
                ? view.settings.ai.model
                : s.setupAiBtn}
            </span>
            <IconChevronRight />
          </button>

          {modelMenuOpen &&
            modelMenuCoords &&
            createPortal(
              <div
                ref={modelMenuRef}
                className="quick-menu"
                role="menu"
                aria-label={s.modelMenuLabel}
                style={
                  {
                    "--quick-menu-bottom": `${modelMenuCoords.bottom}px`,
                    "--quick-menu-left": `${modelMenuCoords.left}px`,
                    "--quick-menu-width": `${modelMenuCoords.width}px`,
                  } as CSSProperties
                }
              >
                <div className="quick-menu__header">
                  {activePreset?.icon && (
                    <span className="quick-menu__header-icon" aria-hidden="true">
                      {activePreset.icon}
                    </span>
                  )}
                  <span>
                    {aiConfigured
                      ? (activePreset?.label ?? view.settings.ai.provider)
                      : s.modelMenuLabel}
                  </span>
                  {loadingModels && (
                    <span className="quick-menu__status">
                      {s.modelMenuLoading}
                    </span>
                  )}
                </div>

                {!aiConfigured ? (
                  <div className="quick-menu__empty">
                    {s.modelMenuUnconfigured}
                  </div>
                ) : (
                  <div className="quick-menu__list">
                    {candidateModels.map((model) => {
                      const active = model === view.settings.ai.model;
                      return (
                        <button
                          key={model}
                          type="button"
                          role="menuitemradio"
                          aria-checked={active}
                          className={`quick-menu__item${active ? " is-selected" : ""}`}
                          title={model}
                          onClick={() => {
                            setModelMenuOpen(false);
                            void onUpdateSettings({
                              ...view.settings,
                              ai: {
                                ...view.settings.ai,
                                model,
                              },
                            });
                          }}
                        >
                          <span className="quick-menu__item-label quick-menu__item-label--mono">
                            {model}
                          </span>
                          {active && (
                            <span
                              className="quick-menu__check"
                              aria-hidden="true"
                            >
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
                    setModelMenuOpen(false);
                    onOpenSettings();
                  }}
                >
                  <IconSettings />
                  <span>{s.modelOpenSettings}</span>
                </button>
              </div>,
              document.body,
            )}

          <button
            type="submit"
            className="ask-composer__send"
            disabled={
              !aiConfigured ||
              loading ||
              view.recordings.length === 0 ||
              draft.trim().length === 0
            }
            aria-label={s.send}
            title={s.send}
          >
            <IconSend />
          </button>
        </div>
      </form>
    </section>
  );
}
