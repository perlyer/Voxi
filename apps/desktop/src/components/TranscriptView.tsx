import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { exportObsidian } from "../api";
import type { PendingAction } from "../hooks/useDesktopState";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  formatRecordingDateTime,
  type AnalysisPreset,
  type AnalysisV1,
  type AudioTracksAvailability,
  type RelatedRecordingSummary,
  type ResultPathKind,
  type TranscriptTurn,
} from "../model";
import { AudioPlayer, type SeekRequest } from "./AudioPlayer";
import { CopyPathMenu } from "./CopyPathMenu";
import { SelectMenu } from "./SelectMenu";
import {
  IconCheck,
  IconClose,
  IconExport,
  IconPlay,
  IconSearch,
  IconSparkles,
} from "./icons";

export interface TranscriptViewProps {
  conversationId: string | null;
  audioBaseUrl: string | null;
  turns: readonly TranscriptTurn[];
  analysis: AnalysisV1 | null;
  audioTracks: AudioTracksAvailability;
  durationMs: number;
  relatedRecordings: readonly RelatedRecordingSummary[];
  recordingTitle: string | null;
  recordingStatus: string | null;
  canTranscribe: boolean;
  aiConfigured: boolean;
  defaultAnalysisPreset?: AnalysisPreset;
  analyzing: boolean;
  initialSeek?: { ms: number; seq: number } | null;
  pending: PendingAction;
  copyFlashKey: number;
  pathCopyFlashKey: number;
  uiLanguage?: string;
  onRenameRecording: (title: string | null) => void;
  onRenameSpeaker?: (oldName: string, newName: string) => void;
  onReTranscribe: () => void;
  onAnalyze: (preset?: AnalysisPreset) => void;
  onCopyAnalysis: () => void;
  onNotify?: (message: string, isError?: boolean) => void;
  onOpenSettings: (category?: "speech" | "ai") => void;
  onOpenRecording: (conversationId: string) => void;
  onCopy: () => void;
  onCopyPath: (kind: ResultPathKind) => void;
  onOpenFolder: () => void;
  onAskAboutCall?: () => void;
}

const ANALYSIS_PRESET_ORDER: readonly AnalysisPreset[] = [
  "auto",
  "daily",
  "one_on_one",
  "client",
  "interview",
];

function findTurnIndexForTimestamp(
  turns: readonly TranscriptTurn[],
  timestampMs: number,
): number {
  if (turns.length === 0) return -1;
  const exact = turns.findIndex(
    (t) => timestampMs >= t.start_ms && timestampMs <= t.end_ms,
  );
  if (exact !== -1) return exact;

  let bestIdx = 0;
  let bestDist = Math.abs(turns[0].start_ms - timestampMs);
  for (let i = 1; i < turns.length; i++) {
    const dist = Math.abs(turns[i].start_ms - timestampMs);
    if (dist < bestDist) {
      bestDist = dist;
      bestIdx = i;
    }
  }
  return bestIdx;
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

function IconRetranscribe() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
        d="M13 8 A5 5 0 1 1 11.5 4.4 M13 2.5 V5.2 H10.3"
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
  conversationId,
  audioBaseUrl,
  turns,
  analysis,
  audioTracks,
  durationMs,
  relatedRecordings,
  recordingTitle,
  recordingStatus,
  canTranscribe,
  aiConfigured,
  defaultAnalysisPreset = "auto",
  analyzing,
  initialSeek = null,
  pending,
  copyFlashKey,
  pathCopyFlashKey,
  uiLanguage,
  onRenameRecording,
  onRenameSpeaker,
  onReTranscribe,
  onAnalyze,
  onCopyAnalysis,
  onNotify,
  onOpenSettings,
  onOpenRecording,
  onCopy,
  onCopyPath,
  onOpenFolder,
  onAskAboutCall,
}: TranscriptViewProps) {
  const s = getStrings(uiLanguage).transcript;
  const gStrings = getStrings(uiLanguage).graph;
  const [draftTitle, setDraftTitle] = useState(recordingTitle ?? "");
  const [query, setQuery] = useState("");
  const [speakerFilter, setSpeakerFilter] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [activeTab, setActiveTab] = useState<"transcript" | "analysis">(
    "transcript",
  );
  const [pendingJumpTs, setPendingJumpTs] = useState<number | null>(
    () => initialSeek?.ms ?? null,
  );
  const [highlightedIdx, setHighlightedIdx] = useState<number | null>(null);
  const [seekRequest, setSeekRequest] = useState<SeekRequest | null>(() =>
    initialSeek &&
    conversationId !== null &&
    (audioTracks.microphone || audioTracks.system)
      ? { ms: initialSeek.ms, autoplay: true, seq: initialSeek.seq }
      : null,
  );
  const [playbackMs, setPlaybackMs] = useState(0);
  const [isAudioPlaying, setIsAudioPlaying] = useState(false);
  const [exportingObsidian, setExportingObsidian] = useState(false);
  const [analysisPreset, setAnalysisPreset] = useState<AnalysisPreset>(
    defaultAnalysisPreset,
  );
  const [editingSpeaker, setEditingSpeaker] = useState<{
    turnIndex: number;
    oldName: string;
    draft: string;
  } | null>(null);
  const seekSeqRef = useRef(0);

  useEffect(() => {
    setAnalysisPreset(defaultAnalysisPreset);
  }, [defaultAnalysisPreset]);

  const speakerIndexMap = useMemo(() => {
    const map = new Map<string, number>();
    for (const turn of turns) {
      if (turn.track === "microphone") continue;
      if (!map.has(turn.speaker)) {
        map.set(turn.speaker, map.size);
      }
    }
    return map;
  }, [turns]);

  const commitSpeakerRename = () => {
    if (!editingSpeaker) return;
    const next = editingSpeaker.draft.trim();
    const prev = editingSpeaker.oldName;
    setEditingSpeaker(null);
    if (next && next !== prev) {
      onRenameSpeaker?.(prev, next);
    }
  };
  const lastConvIdRef = useRef(conversationId);
  const lastAppliedSeekSeqRef = useRef<number | null>(initialSeek?.seq ?? null);
  const turnRefs = useRef<Array<HTMLLIElement | null>>([]);

  useEffect(() => {
    setDraftTitle(recordingTitle ?? "");
  }, [recordingTitle]);

  useEffect(() => {
    if (lastConvIdRef.current === conversationId) return;
    lastConvIdRef.current = conversationId;
    setQuery("");
    setSpeakerFilter(null);
    setHighlightedIdx(null);
    setPendingJumpTs(initialSeek?.ms ?? null);
    setSeekRequest(
      initialSeek &&
        conversationId !== null &&
        (audioTracks.microphone || audioTracks.system)
        ? { ms: initialSeek.ms, autoplay: true, seq: initialSeek.seq }
        : null,
    );
    setPlaybackMs(0);
    setIsAudioPlaying(false);
  }, [conversationId, initialSeek, audioTracks.microphone, audioTracks.system]);

  const hasAudio =
    conversationId !== null && (audioTracks.microphone || audioTracks.system);

  const handlePlayerTimeChange = useCallback((ms: number, playingNow: boolean) => {
    setPlaybackMs(ms);
    setIsAudioPlaying(playingNow);
  }, []);

  const triggerAudioSeek = useCallback(
    (ms: number, autoplay: boolean) => {
      if (!hasAudio) return;
      seekSeqRef.current += 1;
      setSeekRequest({ ms, autoplay, seq: seekSeqRef.current });
    },
    [hasAudio],
  );

  useEffect(() => {
    if (!initialSeek || initialSeek.seq === lastAppliedSeekSeqRef.current) {
      return;
    }
    lastAppliedSeekSeqRef.current = initialSeek.seq;
    setQuery("");
    setActiveTab("transcript");
    setPendingJumpTs(initialSeek.ms);
    triggerAudioSeek(initialSeek.ms, true);
  }, [initialSeek, triggerAudioSeek]);

  useEffect(() => {
    if (copyFlashKey <= 0) return;
    setCopied(true);
    const timer = window.setTimeout(() => setCopied(false), 1_600);
    return () => window.clearTimeout(timer);
  }, [copyFlashKey]);

  useEffect(() => {
    if (activeTab !== "transcript" || pendingJumpTs === null) return;
    const idx = findTurnIndexForTimestamp(turns, pendingJumpTs);
    setPendingJumpTs(null);
    if (idx < 0) return;

    setHighlightedIdx(idx);
    turnRefs.current[idx]?.scrollIntoView?.({
      block: "center",
      behavior: "smooth",
    });

    const timer = window.setTimeout(() => {
      setHighlightedIdx((cur) => (cur === idx ? null : cur));
    }, 2_200);
    return () => window.clearTimeout(timer);
  }, [activeTab, pendingJumpTs, turns]);

  const jumpToTimestamp = (timestampMs: number) => {
    setQuery("");
    setActiveTab("transcript");
    setPendingJumpTs(timestampMs);
    triggerAudioSeek(timestampMs, true);
  };

  const titleDirty = draftTitle.trim() !== (recordingTitle ?? "");
  const saveTitle = () => {
    const title = draftTitle.trim();
    if (title === (recordingTitle ?? "")) return;
    onRenameRecording(title === "" ? null : title);
  };

  const distinctSpeakers = useMemo(() => {
    const list: Array<{ speaker: string; track: "microphone" | "system" }> = [];
    const seen = new Set<string>();
    for (const turn of turns) {
      if (seen.has(turn.speaker)) continue;
      seen.add(turn.speaker);
      list.push({ speaker: turn.speaker, track: turn.track });
    }
    return list;
  }, [turns]);

  useEffect(() => {
    if (
      speakerFilter !== null &&
      !distinctSpeakers.some((item) => item.speaker === speakerFilter)
    ) {
      setSpeakerFilter(null);
    }
  }, [speakerFilter, distinctSpeakers]);

  const normalizedQuery = query.trim().toLowerCase();
  const retranscribeLabel =
    recordingStatus === "recorded" || turns.length === 0
      ? s.transcribe
      : s.reTranscribe;
  const analyzeLabel = analysis ? s.reAnalyzeBtn : s.analyzeBtn;
  const filteredTurns = turns.filter((t) => {
    if (speakerFilter !== null && t.speaker !== speakerFilter) return false;
    if (!normalizedQuery) return true;
    return (
      t.text.toLowerCase().includes(normalizedQuery) ||
      t.speaker.toLowerCase().includes(normalizedQuery)
    );
  });
  const showTabs = turns.length > 0 || analysis !== null || analyzing;

  const entityKindLabel = (kind: string): string => {
    if (
      kind === "project" ||
      kind === "person" ||
      kind === "company" ||
      kind === "topic"
    ) {
      return s.entityKinds[kind];
    }
    return s.entityKinds.topic;
  };

  return (
    <section className="screen screen--transcript" aria-label={s.screenLabel}>
      <header className="transcript-header">
        <div className="transcript-title-row">
          <input
            className="transcript-title"
            aria-label={s.titlePlaceholder}
            placeholder={s.titlePlaceholder}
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
              aria-label={s.saveTitleLabel}
              disabled={pending === "rename_recording"}
              onMouseDown={(e) => e.preventDefault()}
              onClick={saveTitle}
            >
              <IconCheck />
            </button>
          )}
        </div>
        <div className="transcript-toolbar" role="toolbar" aria-label={s.toolbarLabel}>
          <button
            type="button"
            className={`transcript-icon-btn${analyzing ? " is-spinning" : ""}`}
            aria-label={analyzeLabel}
            data-tooltip={
              analyzing
                ? s.analyzingTitle
                : aiConfigured
                  ? s.analyzeTooltipReady
                  : s.analyzeTooltipSetup
            }
            title={aiConfigured ? s.analyzeTooltipReady : s.analyzeTooltipSetup}
            onClick={
              aiConfigured
                ? () => onAnalyze(analysisPreset)
                : () => onOpenSettings("ai")
            }
            disabled={analyzing || turns.length === 0}
          >
            <IconSparkles />
          </button>
          <button
            type="button"
            className={`transcript-icon-btn${pending === "re_transcribe" ? " is-spinning" : ""}`}
            aria-label={retranscribeLabel}
            data-tooltip={retranscribeLabel}
            title={canTranscribe ? s.reTranscribeTooltipReady : s.reTranscribeTooltipSetup}
            onClick={canTranscribe ? onReTranscribe : () => onOpenSettings("speech")}
            disabled={pending === "re_transcribe"}
          >
            <IconRetranscribe />
          </button>
          <button
            type="button"
            className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
            aria-label={copied ? s.copied : s.copyLabel}
            data-tooltip={copied ? s.copied : s.copyTitle}
            title={copied ? s.copied : s.copyTitle}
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
            hasAnalysis={analysis !== null}
            uiLanguage={uiLanguage}
            onSelect={onCopyPath}
          />
          <button
            type="button"
            className="transcript-icon-btn"
            aria-label={s.openFolder}
            data-tooltip={s.openFolder}
            title={s.openFolder}
            onClick={onOpenFolder}
            disabled={pending === "open_folder"}
          >
            <IconFinder />
          </button>
        </div>
      </header>

      {hasAudio && (
        <AudioPlayer
          conversationId={conversationId}
          audioBaseUrl={audioBaseUrl}
          audioTracks={audioTracks}
          durationMs={durationMs}
          turns={turns}
          seekRequest={seekRequest}
          uiLanguage={uiLanguage}
          onTimeChange={handlePlayerTimeChange}
        />
      )}

      {showTabs && (
        <div className="transcript-tabs-bar">
          <div className="transcript-tabs" role="tablist" aria-label={s.screenLabel}>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "transcript"}
              className={`transcript-tab${activeTab === "transcript" ? " is-active" : ""}`}
              onClick={() => setActiveTab("transcript")}
            >
              <span>
                {s.tabTranscript} ({turns.length})
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "analysis"}
              className={`transcript-tab${activeTab === "analysis" ? " is-active" : ""}`}
              onClick={() => setActiveTab("analysis")}
            >
              <span className="transcript-tab__inner">
                <IconSparkles />
                <span>{s.tabAnalysis}</span>
              </span>
            </button>
          </div>
          {turns.length > 0 && onAskAboutCall && (
            <button
              type="button"
              className="pill-btn pill-btn--sm transcript-ask-btn"
              onClick={onAskAboutCall}
            >
              <IconSparkles />
              <span>{s.askAboutCall}</span>
            </button>
          )}
        </div>
      )}

      {activeTab === "transcript" && turns.length > 0 && (
        <div className="transcript-search">
          <div className="transcript-search__wrap">
            <span className="transcript-search__icon" aria-hidden="true">
              <IconSearch />
            </span>
            <input
              type="search"
              className="transcript-search__input"
              placeholder={s.searchPlaceholder}
              value={query}
              onChange={(e) => setQuery(e.currentTarget.value)}
            />
            {normalizedQuery.length > 0 && (
              <div className="transcript-search__end">
                <span className="transcript-search__count">
                  {s.searchCount(filteredTurns.length, turns.length)}
                </span>
                <button
                  type="button"
                  className="transcript-search__clear"
                  aria-label={s.clearSearch}
                  onClick={() => setQuery("")}
                >
                  <IconClose />
                </button>
              </div>
            )}
          </div>
          {distinctSpeakers.length >= 2 && (
            <div
              className="transcript-speaker-filters"
              role="group"
              aria-label={s.speakerFilterLabel}
            >
              <button
                type="button"
                aria-pressed={speakerFilter === null}
                className={`pill-btn pill-btn--sm speaker-filter-chip${
                  speakerFilter === null ? " is-active" : ""
                }`}
                onClick={() => setSpeakerFilter(null)}
              >
                {s.speakerFilterAll}
              </button>
              {distinctSpeakers.map((item) => {
                const active = speakerFilter === item.speaker;
                const colorClass =
                  item.track === "microphone"
                    ? "turn-speaker--mic"
                    : `turn-speaker--sys turn-speaker--sys-${
                        (speakerIndexMap.get(item.speaker) ?? 0) % 4
                      }`;
                return (
                  <button
                    key={item.speaker}
                    type="button"
                    aria-pressed={active}
                    className={`pill-btn pill-btn--sm speaker-filter-chip ${colorClass}${
                      active ? " is-active" : ""
                    }`}
                    onClick={() =>
                      setSpeakerFilter((cur) =>
                        cur === item.speaker ? null : item.speaker,
                      )
                    }
                  >
                    {item.speaker}
                  </button>
                );
              })}
            </div>
          )}
        </div>
      )}

      <div className="transcript-panel">
        {activeTab === "analysis" ? (
          analyzing ? (
            <div className="analysis-empty">
              <p className="analysis-empty__title">{s.analyzingTitle}</p>
              <p className="analysis-empty__copy">{s.analyzingCopy}</p>
              <div className="processing-progress analysis-progress">
                <div className="processing-progress__fill processing-progress__fill--indeterminate" />
              </div>
            </div>
          ) : analysis === null ? (
            <div className="analysis-empty">
              <p className="analysis-empty__copy">{s.analysisEmptyCopy}</p>
              <div className="analysis-preset-row">
                {aiConfigured && (
                  <div className="analysis-preset-select">
                    <SelectMenu
                      ariaLabel={s.analysisPresetLabel}
                      value={analysisPreset}
                      options={ANALYSIS_PRESET_ORDER.map((preset) => ({
                        value: preset,
                        label: s.analysisPresets[preset],
                      }))}
                      onChange={(val) => setAnalysisPreset(val as AnalysisPreset)}
                    />
                  </div>
                )}
                <button
                  type="button"
                  className="btn btn--primary"
                  disabled={turns.length === 0}
                  onClick={
                    aiConfigured
                      ? () => onAnalyze(analysisPreset)
                      : () => onOpenSettings("ai")
                  }
                >
                  {aiConfigured ? s.analysisEmptyAction : s.analysisSetupAction}
                </button>
              </div>
            </div>
          ) : (
            <div className="analysis-view">
              <div className="analysis-toolbar">
                <span className="analysis-model-badge">
                  {s.analysisModelLabel}: {analysis.model}
                </span>
                <div className="analysis-toolbar__actions">
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={pending === "copy_analysis"}
                    onClick={onCopyAnalysis}
                  >
                    {s.analysisCopyBtn}
                  </button>
                  {conversationId && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      disabled={exportingObsidian}
                      onClick={async () => {
                        setExportingObsidian(true);
                        try {
                          const res = await exportObsidian(null, conversationId);
                          onNotify?.(s.obsidianExported(res.output_dir), false);
                        } catch (err) {
                          onNotify?.(
                            err instanceof Error ? err.message : String(err),
                            true,
                          );
                        } finally {
                          setExportingObsidian(false);
                        }
                      }}
                    >
                      <IconExport />
                      <span>{s.exportObsidian}</span>
                    </button>
                  )}
                  {aiConfigured && (
                    <div className="analysis-preset-select">
                      <SelectMenu
                        ariaLabel={s.analysisPresetLabel}
                        value={analysisPreset}
                        options={ANALYSIS_PRESET_ORDER.map((preset) => ({
                          value: preset,
                          label: s.analysisPresets[preset],
                        }))}
                        onChange={(val) => setAnalysisPreset(val as AnalysisPreset)}
                      />
                    </div>
                  )}
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={
                      aiConfigured
                        ? () => onAnalyze(analysisPreset)
                        : () => onOpenSettings("ai")
                    }
                  >
                    {s.reAnalyzeBtn}
                  </button>
                </div>
              </div>

              {analysis.summary.trim() !== "" && (
                <section className="analysis-card">
                  <h3 className="analysis-card__heading">
                    {s.analysisSummaryHeading}
                  </h3>
                  {analysis.title.trim() !== "" &&
                    analysis.title.trim() !== (recordingTitle ?? "").trim() && (
                      <div className="analysis-title-suggestion">
                        <span className="analysis-title-suggestion__text">
                          {analysis.title}
                        </span>
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          onClick={() => {
                            setDraftTitle(analysis.title);
                            onRenameRecording(analysis.title);
                          }}
                        >
                          {s.analysisApplyTitle}
                        </button>
                      </div>
                    )}
                  <p className="analysis-summary">{analysis.summary}</p>
                </section>
              )}

              {analysis.key_points.length > 0 && (
                <section className="analysis-card">
                  <div className="analysis-card__head">
                    <h3 className="analysis-card__heading">
                      {s.analysisKeyPointsHeading}
                    </h3>
                    <span className="analysis-card__hint">
                      {s.analysisJumpHint}
                    </span>
                  </div>
                  <div className="analysis-keypoints">
                    {analysis.key_points.map((kp, idx) => (
                      <button
                        key={`${kp.timestamp_ms}-${idx}`}
                        type="button"
                        className="analysis-keypoint"
                        onClick={() => jumpToTimestamp(kp.timestamp_ms)}
                      >
                        <span className="analysis-keypoint__ts">
                          [{formatMmSs(kp.timestamp_ms)}]
                        </span>
                        <span className="analysis-keypoint__body">
                          <strong>{kp.label}</strong>
                          {kp.detail && <span>{kp.detail}</span>}
                        </span>
                      </button>
                    ))}
                  </div>
                </section>
              )}

              <section className="analysis-card">
                <h3 className="analysis-card__heading">
                  {s.analysisActionsHeading}
                </h3>
                {analysis.action_items.length === 0 ? (
                  <p className="analysis-muted">{s.analysisNoActions}</p>
                ) : (
                  <ul className="analysis-actions-list">
                    {analysis.action_items.map((item, idx) => (
                      <li key={idx} className="analysis-action">
                        {item.owner && (
                          <span className="analysis-action__owner">
                            {item.owner}
                          </span>
                        )}
                        <span>{item.task}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </section>

              {analysis.entities.length > 0 && (
                <section className="analysis-card">
                  <h3 className="analysis-card__heading">
                    {s.analysisEntitiesHeading}
                  </h3>
                  <div className="analysis-entities">
                    {analysis.entities.map((entity, idx) => (
                      <span
                        key={`${entity.kind}-${entity.name}-${idx}`}
                        className={`analysis-entity analysis-entity--${entity.kind}`}
                      >
                        <span className="analysis-entity__kind">
                          {entityKindLabel(entity.kind)}
                        </span>
                        <span>{entity.name}</span>
                      </span>
                    ))}
                  </div>
                </section>
              )}

              {relatedRecordings.length > 0 && (
                <section className="analysis-card">
                  <h3 className="analysis-card__heading">
                    {s.relatedCallsHeading}
                  </h3>
                  <div className="related-calls-list">
                    {relatedRecordings.map((rel) => (
                      <button
                        key={rel.conversation_id}
                        type="button"
                        className="related-call-item"
                        onClick={() => onOpenRecording(rel.conversation_id)}
                      >
                        <div className="related-call-item__main">
                          <strong>{rel.title}</strong>
                          <span>
                            {rel.reason ||
                              (rel.relation === "ai_related"
                                ? gStrings.reasonSemantic
                                : gStrings.reasonSharedEntities)}
                          </span>
                        </div>
                        <div className="related-call-item__meta">
                          <span>
                            {formatRecordingDateTime(
                              rel.created_at_ms,
                              uiLanguage ?? "ru",
                            )}
                          </span>
                          <span className="related-call-item__action">
                            {s.openRelatedCall} →
                          </span>
                        </div>
                      </button>
                    ))}
                  </div>
                </section>
              )}
            </div>
          )
        ) : turns.length === 0 ? (
          <div className="transcript-empty">
            <p>
              {recordingStatus === "recorded" ? s.emptyRecorded : s.emptyNoSpeech}
            </p>
            <button
              type="button"
              className="btn btn--primary"
              onClick={canTranscribe ? onReTranscribe : () => onOpenSettings("speech")}
            >
              {canTranscribe ? s.transcribeNow : s.setupWhisper}
            </button>
          </div>
        ) : filteredTurns.length === 0 ? (
          <p className="transcript-empty">{s.noSearchResults(query)}</p>
        ) : (
          <>
            <ol className="transcript-list">
              {filteredTurns.map((turn, index) => {
                const isActivePlayback =
                  isAudioPlaying &&
                  playbackMs >= turn.start_ms &&
                  playbackMs <= turn.end_ms + 350;
                const itemClasses = [
                  !normalizedQuery && highlightedIdx === index
                    ? "is-highlighted"
                    : "",
                  isActivePlayback ? "is-playing" : "",
                ]
                  .filter(Boolean)
                  .join(" ");

                return (
                  <li
                    key={`${turn.start_ms}-${turn.end_ms}-${index}`}
                    ref={(node) => {
                      if (!normalizedQuery) {
                        turnRefs.current[index] = node;
                      }
                    }}
                    className={itemClasses || undefined}
                  >
                    <div className="turn-meta">
                      {hasAudio ? (
                        <button
                          type="button"
                          className={`turn-time-btn${isActivePlayback ? " is-active" : ""}`}
                          title={s.jumpPlayTurn}
                          onClick={() => triggerAudioSeek(turn.start_ms, true)}
                        >
                          <span className="turn-time-btn__icon" aria-hidden="true">
                            <IconPlay />
                          </span>
                          <span>
                            {formatMmSs(turn.start_ms)}–{formatMmSs(turn.end_ms)}
                          </span>
                        </button>
                      ) : (
                        <span className="turn-time">
                          {formatMmSs(turn.start_ms)}–{formatMmSs(turn.end_ms)}
                        </span>
                      )}
                      {(() => {
                        const speakerColorClass =
                          turn.track === "microphone"
                            ? "turn-speaker--mic"
                            : `turn-speaker--sys turn-speaker--sys-${
                                (speakerIndexMap.get(turn.speaker) ?? 0) % 4
                              }`;

                        if (editingSpeaker && editingSpeaker.turnIndex === index) {
                          return (
                            <input
                              type="text"
                              className="turn-speaker-edit"
                              autoFocus
                              aria-label={s.renameSpeakerSave}
                              value={editingSpeaker.draft}
                              onChange={(e) =>
                                setEditingSpeaker({
                                  ...editingSpeaker,
                                  draft: e.target.value,
                                })
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  e.preventDefault();
                                  commitSpeakerRename();
                                } else if (e.key === "Escape") {
                                  e.preventDefault();
                                  setEditingSpeaker(null);
                                }
                              }}
                              onBlur={commitSpeakerRename}
                            />
                          );
                        }

                        if (onRenameSpeaker) {
                          return (
                            <button
                              type="button"
                              className={`turn-speaker turn-speaker-btn ${speakerColorClass}`}
                              title={s.renameSpeakerHint}
                              onClick={() =>
                                setEditingSpeaker({
                                  turnIndex: index,
                                  oldName: turn.speaker,
                                  draft: turn.speaker,
                                })
                              }
                            >
                              {turn.speaker}
                            </button>
                          );
                        }

                        return (
                          <strong className={`turn-speaker ${speakerColorClass}`}>
                            {turn.speaker}
                          </strong>
                        );
                      })()}
                    </div>
                    <p className="turn-text">{turn.text}</p>
                  </li>
                );
              })}
            </ol>

            {relatedRecordings.length > 0 && analysis === null && (
              <section className="analysis-card transcript-related-card">
                <h3 className="analysis-card__heading">
                  {s.relatedCallsHeading}
                </h3>
                <div className="related-calls-list">
                  {relatedRecordings.map((rel) => (
                    <button
                      key={rel.conversation_id}
                      type="button"
                      className="related-call-item"
                      onClick={() => onOpenRecording(rel.conversation_id)}
                    >
                      <div className="related-call-item__main">
                        <strong>{rel.title}</strong>
                        <span>
                          {rel.reason ||
                            (rel.relation === "ai_related"
                              ? gStrings.reasonSemantic
                              : gStrings.reasonSharedEntities)}
                        </span>
                      </div>
                      <div className="related-call-item__meta">
                        <span>
                          {formatRecordingDateTime(
                            rel.created_at_ms,
                            uiLanguage ?? "ru",
                          )}
                        </span>
                        <span className="related-call-item__action">
                          {s.openRelatedCall} →
                        </span>
                      </div>
                    </button>
                  ))}
                </div>
              </section>
            )}
          </>
        )}
      </div>
    </section>
  );
}
