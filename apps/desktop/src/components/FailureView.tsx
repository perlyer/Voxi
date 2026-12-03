import { Toast } from "./Toast";

export interface FailureViewProps {
  message: string;
  onNewRecording: () => void;
  onOpenSettings: () => void;
  pending: boolean;
}

export function FailureView({
  message,
  onNewRecording,
  onOpenSettings,
  pending,
}: FailureViewProps) {
  return (
    <section className="screen screen--center" aria-label="Ошибка">
      <p className="meta-label">Ошибка</p>
      <Toast tone="error" message={message} />
      <div className="actions">
        <button
          type="button"
          className="btn btn--primary"
          onClick={onNewRecording}
          disabled={pending}
        >
          Новая запись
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
