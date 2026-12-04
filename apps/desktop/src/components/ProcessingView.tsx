import { getStrings } from "../i18n";
import type { ProcessingStatusView } from "../model";
import { BrandMark } from "./BrandMark";

export function ProcessingView({
  processing,
  uiLanguage,
}: {
  processing: ProcessingStatusView;
  uiLanguage?: string;
}) {
  const s = getStrings(uiLanguage).processing;

  return (
    <section className="screen screen--center" aria-label={s.screenLabel}>
      <BrandMark
        className="brand-mark brand-mark--stage"
        variant="wide"
        mood="processing"
      />
      <p className="meta-label">{s.localWhisper}</p>
      <p className="processing-percent">{processing.percent}%</p>
      <h2 className="hero-title processing-stage">{processing.stage_label}</h2>
      <div
        className="processing-progress"
        role="progressbar"
        aria-label={processing.stage_label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={processing.percent}
      >
        <div
          className="processing-progress__fill"
          style={{ width: `${processing.percent}%` }}
        />
      </div>
      <p className="processing-status" role="status">
        {s.segmentProgress(
          processing.completed_segments,
          processing.total_segments,
        )}
      </p>
    </section>
  );
}
