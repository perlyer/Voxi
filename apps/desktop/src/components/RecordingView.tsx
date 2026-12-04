import { useEffect, useState } from "react";

import { renderAsciiLevelBadge } from "../asciiFx";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  type RecordingStatusView,
  type TranscriptionMode,
} from "../model";
import { IconStop } from "./icons";

const WAVE_SAMPLES = 64;

export interface RecordingViewProps {
  recording: RecordingStatusView;
  transcriptionMode: TranscriptionMode;
  pending: boolean;
  uiLanguage?: string;
  onStop: () => void;
}

function emptyWave(): number[] {
  return Array.from({ length: WAVE_SAMPLES }, () => 0);
}

function barHeightPercent(level: number): number {
  if (level <= 2) return 10;
  return Math.min(100, Math.round(14 + level * 0.86));
}

function Waveform({
  label,
  active,
  activeText,
  silentText,
  samples,
}: {
  label: string;
  active: boolean;
  activeText: string;
  silentText: string;
  samples: readonly number[];
}) {
  return (
    <li aria-live="polite">
      <div className="track-head">
        <span className="track-name">{label}</span>
        <span className={`track-state${active ? " is-live" : ""}`}>
          {active ? activeText : silentText}{" "}
          <span className="track-state__ascii" aria-hidden="true">
            {renderAsciiLevelBadge(samples[samples.length - 1] ?? 0)}
          </span>
        </span>
      </div>
      <div
        className={`wave${active ? " is-live" : ""}`}
        role="img"
        aria-label={`${label}: ${active ? activeText : silentText}`}
      >
        {samples.map((level, index) => (
          <span
            key={index}
            className="wave-bar"
            style={{ height: `${barHeightPercent(level)}%` }}
          />
        ))}
      </div>
    </li>
  );
}

export function RecordingView({
  recording,
  transcriptionMode,
  pending,
  uiLanguage,
  onStop,
}: RecordingViewProps) {
  const s = getStrings(uiLanguage).recording;
  const [microphoneWave, setMicrophoneWave] = useState(emptyWave);
  const [systemWave, setSystemWave] = useState(emptyWave);

  useEffect(() => {
    setMicrophoneWave((prev) => [...prev.slice(1), recording.microphone_level]);
  }, [recording.microphone_level, recording.elapsed_ms]);

  useEffect(() => {
    setSystemWave((prev) => [...prev.slice(1), recording.system_level]);
  }, [recording.system_level, recording.elapsed_ms]);

  return (
    <section className="screen screen--recording" aria-label={s.screenLabel}>
      <p className="status-row">
        <span className="status-dot status-dot--live" aria-hidden="true" />
        <span>
          {s.status} {transcriptionMode === "live" ? s.liveSuffix : ""}
        </span>
      </p>
      <p className="timer" role="status">
        {formatMmSs(recording.elapsed_ms)}
      </p>
      <ul className="track-list track-list--wave">
        <Waveform
          label={s.microphone}
          active={recording.microphone_active}
          activeText={s.active}
          silentText={s.silent}
          samples={microphoneWave}
        />
        <Waveform
          label={s.systemAudio}
          active={recording.system_active}
          activeText={s.active}
          silentText={s.silent}
          samples={systemWave}
        />
      </ul>

      {transcriptionMode === "live" && (
        <div className="live-feed" aria-label={s.liveFeedLabel}>
          <div className="live-feed__header">
            <span className="status-dot status-dot--live" aria-hidden="true" />
            <span>{s.liveFeedTitle}</span>
          </div>
          {recording.live_turns.length === 0 ? (
            <p className="live-feed__empty">{s.liveFeedEmpty}</p>
          ) : (
            <ol className="live-feed__list">
              {recording.live_turns.slice(-6).map((turn, idx) => (
                <li key={`${turn.start_ms}-${idx}`}>
                  <span className="turn-time">{formatMmSs(turn.start_ms)}</span>
                  <span
                    className={`turn-speaker ${
                      turn.track === "microphone"
                        ? "turn-speaker--mic"
                        : "turn-speaker--sys"
                    }`}
                  >
                    {turn.speaker}
                  </span>
                  <span className="live-feed__text">{turn.text}</span>
                </li>
              ))}
            </ol>
          )}
        </div>
      )}

      <div className="actions">
        <button
          type="button"
          className="btn btn--stop btn--with-icon"
          onClick={onStop}
          disabled={pending}
        >
          <span className="btn__icon btn__icon--stop" aria-hidden="true">
            <IconStop />
          </span>
          <span>{s.stop}</span>
        </button>
      </div>
    </section>
  );
}
