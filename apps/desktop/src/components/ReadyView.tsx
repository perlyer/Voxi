import { engineBadgeLabel, type DesktopViewState } from "../model";
import { BrandMark } from "./BrandMark";

export interface ReadyViewProps {
  view: DesktopViewState;
  pending: boolean;
  onStart: () => void;
  onOpenSettings: () => void;
}

export function ReadyView({
  view,
  pending,
  onStart,
  onOpenSettings,
}: ReadyViewProps) {
  const readyForAsr =
    view.engine.server_found && view.engine.active_model_installed;

  return (
    <section className="screen screen--ready" aria-label="Готов к записи">
      <div className="ready-brand">
        <div className="brand-lockup">
          <BrandMark className="brand-mark" />
          <h1 className="brand">Voxi</h1>
        </div>
        <button
          type="button"
          className={`engine-pill ${readyForAsr ? "is-ready" : "is-setup"}`}
          onClick={onOpenSettings}
          title="Открыть настройки Whisper"
        >
          <span className="status-dot" aria-hidden="true" />
          <span>{engineBadgeLabel(view)}</span>
        </button>
      </div>

      <p className="ready-subtitle">
        Локальная запись микрофона и системного звука с расшифровкой на вашем ПК.
      </p>

      {!readyForAsr && (
        <p className="ready-hint">
          Запись работает сразу, а для расшифровки речи{" "}
          <button
            type="button"
            className="inline-link"
            onClick={onOpenSettings}
          >
            настройте локальный Whisper
          </button>
          .
        </p>
      )}

      <div className="actions">
        <button
          type="button"
          className="btn btn--primary"
          onClick={onStart}
          disabled={pending}
        >
          Начать запись
        </button>
        <button
          type="button"
          className="btn btn--ghost"
          onClick={onOpenSettings}
        >
          Настройки
        </button>
      </div>
    </section>
  );
}
