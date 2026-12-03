import type { ReactNode } from "react";

export type ToastTone = "success" | "error";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastProps {
  tone: ToastTone;
  message: string;
  action?: ToastAction;
  role?: "status" | "alert";
}

export function Toast({ tone, message, action, role }: ToastProps) {
  const resolvedRole = role ?? (tone === "success" ? "status" : "alert");
  return (
    <div className={`toast toast--${tone}`} role={resolvedRole}>
      <p className="toast__message">{message}</p>
      {action !== undefined && (
        <button type="button" className="toast__action" onClick={action.onClick}>
          {action.label}
        </button>
      )}
    </div>
  );
}

export function ToastHost({ children }: { children: ReactNode }) {
  return <div className="toast-host">{children}</div>;
}
