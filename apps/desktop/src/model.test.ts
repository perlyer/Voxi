import { describe, expect, it } from "vitest";

import {
  DEFAULT_AI_SETTINGS,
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
      whisper_found: true,
      whisper_path: "/opt/homebrew/bin/whisper-server",
      sherpa_found: false,
      sherpa_path: null,
      can_auto_download_sherpa: true,
      installed_models: ["base"],
      active_model_installed: true,
      download_progress: null,
      preflight_issues: [],
    },
    settings: {
      asr_engine: "whisper",
      model_id: "base",
      backend: "auto",
      language: "auto",
      transcription_mode: "live",
      custom_vocabulary: [],
      custom_binary_path: null,
      custom_sherpa_path: null,
      ui_language: "ru",
      ai: DEFAULT_AI_SETTINGS,
    },
    recording: null,
    processing: null,
    recordings: [],
    selected_conversation_id: null,
    recording_title: null,
    turns: [],
    analysis: null,
    audio_base_url: null,
    audio_tracks: { microphone: false, system: false },
    related_recordings: [],
    analyzing_conversation_id: null,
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

  it("derives engine badge label for Whisper and GigaAM states", () => {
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

    expect(
      engineBadgeLabel(
        sampleState({
          settings: {
            ...sampleState().settings,
            asr_engine: "giga_am",
            model_id: "giga_am_v3_e2e_rnnt",
          },
        }),
      ),
    ).toBe("GigaAM · v3 RNN-T");

    expect(
      engineBadgeLabel(
        sampleState({
          engine: {
            ...sampleState().engine,
            server_found: false,
          },
          settings: {
            ...sampleState().settings,
            asr_engine: "giga_am",
            model_id: "giga_am_v3_e2e_rnnt",
          },
        }),
      ),
    ).toBe("Настроить GigaAM");
  });

  it("validates incoming state payloads and applies safe defaults", () => {
    expect(parseDesktopViewState(null)).toBeNull();
    expect(parseDesktopViewState({ revision: "bad" })).toBeNull();
    const parsed = parseDesktopViewState(sampleState());
    expect(parsed).not.toBeNull();
    expect(parsed?.settings.asr_engine).toBe("whisper");
  });
});
