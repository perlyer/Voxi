import type { ReactNode } from "react";

import type { AppSettings, DesktopViewState, SidebarView } from "../model";
import { CursorDotField } from "./AsciiEffects";
import { LibrarySidebar } from "./LibrarySidebar";
import type { SettingsCategory } from "./SettingsModal";

export interface AppShellProps {
  view: DesktopViewState;
  activeView: SidebarView;
  newRecordingPending: boolean;
  selectionLocked: boolean;
  hideSidebar?: boolean;
  onChangeView: (view: SidebarView) => void;
  onToggleAsk: () => void;
  onSelectRecording: (conversationId: string) => void;
  onRenameRecording: (conversationId: string, title: string | null) => void;
  onDeleteRecording: (conversationId: string) => void;
  onNewRecording: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
  onUpdateSettings: (settings: AppSettings) => Promise<void>;
  children: ReactNode;
  toast?: ReactNode;
}

export function AppShell({
  view,
  activeView,
  newRecordingPending,
  selectionLocked,
  hideSidebar = false,
  onChangeView,
  onToggleAsk,
  onSelectRecording,
  onRenameRecording,
  onDeleteRecording,
  onNewRecording,
  onOpenSettings,
  onUpdateSettings,
  children,
  toast = null,
}: AppShellProps) {
  const hasRecordings =
    !hideSidebar &&
    (view.recordings.length > 0 ||
      view.recording !== null ||
      view.processing !== null);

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
          activeView={activeView}
          newRecordingPending={newRecordingPending}
          selectionLocked={selectionLocked}
          onChangeView={onChangeView}
          onToggleAsk={onToggleAsk}
          onSelectRecording={onSelectRecording}
          onRenameRecording={onRenameRecording}
          onDeleteRecording={onDeleteRecording}
          onNewRecording={onNewRecording}
          onOpenSettings={onOpenSettings}
          onUpdateSettings={onUpdateSettings}
        />
      )}
      <div className={`app-main${activeView === "graph" ? " app-main--graph" : ""}`}>
        {activeView !== "graph" && (
          <CursorDotField dimmed={view.stage === "result_ready"} />
        )}
        {children}
      </div>
    </main>
  );
}
