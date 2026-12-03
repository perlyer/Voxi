import { describe, expect, it } from "vitest";

import {
  engineBadgeLabel,
  formatMmSs,
  formatStorageSize,
  parseDesktopViewState,
  type DesktopViewState,
} from "./model";

function sampleState(overrides: Partial<DesktopViewState> = {}): DesktopViewState {
  return {
    revision: 1,
    stage: "ready",
    engine: {
      platform: "macos",
      server_found: true,
      server_path: "/opt/homebrew/bin/whisper-server",
      can_auto_download_engine: false,
      installed_models: ["base"],
      active_model_installed: true,
      download_progress: null,
      preflight_issues: [],
    },
    settings: {
      model_id: "base",
      backend: "auto",
      language: "auto",
      transcription_mode: "live",
      custom_vocabulary: [],
      custom_binary_path: null,
      ui_language: "ru",
    },
    recording: null,
    processing: null,
    recordings: [],
    selected_conversation_id: null,
    recording_title: null,
    turns: [],
    error_message: null,
    ...overrides,
  };
}

describe("model helpers", () => {
  it("formats durations cleanly", () => {
    expect(formatMmSs(0)).toBe("00:00");
    expect(formatMmSs(65_000)).toBe("01:05");
    expect(formatMmSs(3_661_000)).toBe("1:01:01");
  });

  it("formats storage sizes cleanly", () => {
    expect(formatStorageSize(512)).toBe("512 Б");
    expect(formatStorageSize(2_048)).toBe("2 КБ");
    expect(formatStorageSize(5 * 1024 * 1024)).toBe("5.0 МБ");
  });

  it("derives engine badge label for configured and unconfigured states", () => {
    expect(engineBadgeLabel(sampleState())).toBe("Metal · Base");
    expect(
      engineBadgeLabel(
        sampleState({
          engine: {
            ...sampleState().engine,
            server_found: false,
          },
        }),
      ),
    ).toBe("Настроить Whisper");
  });

  it("validates incoming state payloads", () => {
    expect(parseDesktopViewState(null)).toBeNull();
    expect(parseDesktopViewState({ revision: "bad" })).toBeNull();
    expect(parseDesktopViewState(sampleState())).not.toBeNull();
  });
});
