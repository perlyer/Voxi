import { getStrings } from "../i18n";
import { engineBadgeLabel, type DesktopViewState } from "../model";
import { BrandMark } from "./BrandMark";
import {
  IconChevronRight,
  IconOpenAi,
  IconRecordDot,
  IconSber,
  IconSettings,
} from "./icons";

export interface ReadyViewProps {
  view: DesktopViewState;
  pending: boolean;
  onStart: () => void;
  onOpenSettings: () => void;
  onOpenOnboarding?: () => void;
}

export function ReadyView({
  view,
  pending,
  onStart,
  onOpenSettings,
  onOpenOnboarding,
}: ReadyViewProps) {
  const readyForAsr =
    view.engine.server_found && view.engine.active_model_installed;
  const s = getStrings(view.settings.ui_language).ready;

  return (
    <section className="screen screen--center screen--ready" aria-label={s.screenLabel}>
      <div className="brand-lockup brand-lockup--hero">
        <BrandMark
          className="brand-mark brand-mark--hero"
          variant="wide"
          mood="idle"
        />
        <h1 className="brand brand--hero">Voxi</h1>
      </div>

      <button
        type="button"
        className={`engine-pill ${readyForAsr ? "is-ready" : "is-setup"}`}
        onClick={onOpenSettings}
        title={getStrings(view.settings.ui_language).sidebar.settingsTooltip}
      >
        <span className="engine-pill__icon" aria-hidden="true">
          {(view.settings.asr_engine ?? "whisper") === "giga_am" ? (
            <IconSber />
          ) : (
            <IconOpenAi />
          )}
        </span>
        <span>{engineBadgeLabel(view)}</span>
        <span className="engine-pill__chevron" aria-hidden="true">
          <IconChevronRight />
        </span>
      </button>

      <p className="hero-copy">{s.subtitle}</p>

      {!readyForAsr && (
        <p className="ready-hint">
          {s.setupHintPrefix}
          <button
            type="button"
            className="inline-link"
            onClick={onOpenSettings}
          >
            {s.setupHintLink}
          </button>
          .
        </p>
      )}

      <div className="actions">
        <button
          type="button"
          className="btn btn--primary btn--with-icon"
          onClick={onStart}
          disabled={pending}
        >
          <span className="btn__icon btn__icon--rec" aria-hidden="true">
            <IconRecordDot />
          </span>
          <span>{s.startRecording}</span>
        </button>
        <button
          type="button"
          className="btn btn--ghost btn--with-icon"
          onClick={onOpenSettings}
        >
          <span className="btn__icon" aria-hidden="true">
            <IconSettings />
          </span>
          <span>{s.settings}</span>
        </button>
      </div>

      {onOpenOnboarding && (
        <button
          type="button"
          className="inline-link ready-wizard-btn"
          onClick={onOpenOnboarding}
        >
          <span>{s.setupWizard}</span>
        </button>
      )}
    </section>
  );
}
