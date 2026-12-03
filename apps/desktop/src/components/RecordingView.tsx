import { useEffect, useState } from "react";

import {
  formatMmSs,
  type RecordingStatusView,
  type TranscriptionMode,
} from "../model";

const WAVE_SAMPLES = 48;

export interface RecordingViewProps {
  recording: RecordingStatusView;
  transcriptionMode: TranscriptionMode;
  pending: boolean;
  onStop: () => void;
}

function emptyWave(): number[] {
  return Array.from({ length: WAVE_SAMPLES }, () => 0);
}

function barHeightPercent(level: number): number {
  if (level <= 0) return 10;
  const boosted = Math.min(100, Math.round(level * 1.25 + 8));
  return Math.max(14, boosted);
}

function Waveform({
  label,
  active,
  samples,
}: {
  label: string;
  active: boolean;
  samples: readonly number[];
}) {
  return (
    <li aria-live="polite">
      <div className="track-head">
        <span className="track-name">{label}</span>
        <span className={`track-state${active ? " is-live" : ""}`}>
          {active ? "слышит" : "тишина"}
        </span>
      </div>
      <div
        className={`wave${active ? " is-live" : ""}`}
        role="img"
        aria-label={active ? `${label}: слышит` : `${label}: тишина`}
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
  onStop,
}: RecordingViewProps) {
  const [microphoneWave, setMicrophoneWave] = useState(emptyWave);
  const [systemWave, setSystemWave] = useState(emptyWave);

  useEffect(() => {
    setMicrophoneWave((prev) => [...prev.slice(1), recording.microphone_level]);
  }, [recording.microphone_level, recording.elapsed_ms]);

  useEffect(() => {
    setSystemWave((prev) => [...prev.slice(1), recording.system_level]);
  }, [recording.system_level, recording.elapsed_ms]);

  return (
    <section className="screen" aria-label="Идёт запись">
      <p className="status-row">
        <span className="status-dot status-dot--live" aria-hidden="true" />
        <span>
          Запись {transcriptionMode === "live" ? "· Live Whisper" : ""}
        </span>
      </p>
      <p className="timer" role="status">
        {formatMmSs(recording.elapsed_ms)}
      </p>
      <ul className="track-list track-list--wave">
        <Waveform
          label="Микрофон"
          active={recording.microphone_active}
          samples={microphoneWave}
        />
        <Waveform
          label="Системный звук"
          active={recording.system_active}
          samples={systemWave}
        />
      </ul>

      {transcriptionMode === "live" && (
        <div className="live-feed" aria-label="Живая расшифровка">
          {recording.live_turns.length === 0 ? (
            <p className="live-feed__empty">
              Речь распознаётся автоматически во время пауз…
            </p>
          ) : (
            <ol className="live-feed__list">
              {recording.live_turns.slice(-6).map((turn, idx) => (
                <li key={`${turn.start_ms}-${idx}`}>
                  <span className="turn-time">{formatMmSs(turn.start_ms)}</span>{" "}
                  <strong>{turn.speaker}:</strong> {turn.text}
                </li>
              ))}
            </ol>
          )}
        </div>
      )}

      <div className="actions">
        <button
          type="button"
          className="btn btn--primary"
          onClick={onStop}
          disabled={pending}
        >
          Остановить
        </button>
      </div>
    </section>
  );
}
