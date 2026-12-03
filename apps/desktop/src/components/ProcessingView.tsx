import type { ProcessingStatusView } from "../model";

export function ProcessingView({
  processing,
}: {
  processing: ProcessingStatusView;
}) {
  return (
    <section className="screen screen--center" aria-label="Обработка записи">
      <p className="meta-label">Локальный Whisper</p>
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
        Фрагмент {processing.completed_segments} из {processing.total_segments}
      </p>
    </section>
  );
}
