import type { ReactNode } from "react";

import type { DesktopViewState } from "../model";
import { LibrarySidebar } from "./LibrarySidebar";

export interface AppShellProps {
  view: DesktopViewState;
  newRecordingPending: boolean;
  selectionLocked: boolean;
  onSelectRecording: (conversationId: string) => void;
  onRenameRecording: (conversationId: string, title: string | null) => void;
  onDeleteRecording: (conversationId: string) => void;
  onNewRecording: () => void;
  onOpenSettings: () => void;
  children: ReactNode;
  toast?: ReactNode;
}

export function AppShell({
  view,
  newRecordingPending,
  selectionLocked,
  onSelectRecording,
  onRenameRecording,
  onDeleteRecording,
  onNewRecording,
  onOpenSettings,
  children,
  toast = null,
}: AppShellProps) {
  const hasRecordings =
    view.recordings.length > 0 ||
    view.recording !== null ||
    view.processing !== null;

  return (
    <main
      className={`app-shell ${
        hasRecordings ? "app-shell--library" : "app-shell--empty"
      }`}
    >
      {toast}
      {hasRecordings && (
        <LibrarySidebar
          view={view}
          newRecordingPending={newRecordingPending}
          selectionLocked={selectionLocked}
          onSelectRecording={onSelectRecording}
          onRenameRecording={onRenameRecording}
          onDeleteRecording={onDeleteRecording}
          onNewRecording={onNewRecording}
          onOpenSettings={onOpenSettings}
        />
      )}
      <div className="app-main">{children}</div>
    </main>
  );
}
