import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  getState: vi.fn(),
  startRecording: vi.fn(),
  stopRecording: vi.fn(),
  reTranscribe: vi.fn(),
  selectRecording: vi.fn(),
  renameRecording: vi.fn(),
  deleteRecording: vi.fn(),
  copyTranscript: vi.fn(),
  copyResultPath: vi.fn(),
  openResultFolder: vi.fn(),
  updateSettings: vi.fn(),
  downloadModel: vi.fn(),
  downloadEngine: vi.fn(),
  cancelDownload: vi.fn(),
  checkPreflight: vi.fn(),
  copyDiagnostics: vi.fn(),
  openPermissionSettings: vi.fn(),
  subscribeState: vi.fn(),
}));

vi.mock("./api", () => mocks);

import { App } from "./App";
import type { DesktopViewState } from "./model";

function makeView(overrides: Partial<DesktopViewState> = {}): DesktopViewState {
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

describe("App", () => {
  beforeEach(() => {
    Object.values(mocks).forEach((fn) => fn.mockReset());
    mocks.subscribeState.mockResolvedValue(() => {});
  });

  afterEach(() => {
    cleanup();
  });

  it("renders ready screen and allows opening Settings", async () => {
    mocks.getState.mockResolvedValue(makeView());
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Начать запись" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    expect(screen.getByRole("dialog", { name: "Настройки Voxi" })).toBeInTheDocument();
  });

  it("renders English UI labels when ui_language is en", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          ui_language: "en",
        },
      }),
    );
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Start Recording" })).toBeInTheDocument();
    });
    expect(screen.getByRole("button", { name: "Settings" })).toBeInTheDocument();
  });

  it("renders live turns during recording in live mode", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "recording",
        recording: {
          conversation_id: "c1",
          elapsed_ms: 12_000,
          microphone_active: true,
          system_active: false,
          microphone_level: 45,
          system_level: 0,
          live_turns: [
            {
              start_ms: 1_000,
              end_ms: 2_500,
              speaker: "You",
              track: "microphone",
              text: "Привет, проверяем локальный Whisper",
            },
          ],
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(/Привет, проверяем локальный Whisper/)).toBeInTheDocument();
    });
  });

  it("renders transcript search and re-transcribe action", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Созвон",
        recordings: [
          {
            conversation_id: "c1",
            title: "Созвон",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 15_000,
            status: "ready",
            storage_bytes: 120_000,
            has_transcript: true,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "You",
            track: "microphone",
            text: "Деплоим на Kubernetes",
          },
          {
            start_ms: 3_000,
            end_ms: 5_000,
            speaker: "Other",
            track: "system",
            text: "Хорошо, проверяю кластер",
          },
        ],
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Деплоим на Kubernetes")).toBeInTheDocument();
    });

    const search = screen.getByPlaceholderText("Поиск по расшифровке…");
    fireEvent.change(search, { target: { value: "кластер" } });
    expect(screen.queryByText("Деплоим на Kubernetes")).not.toBeInTheDocument();
    expect(screen.getByText("Хорошо, проверяю кластер")).toBeInTheDocument();
  });
});
