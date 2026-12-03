/// <reference types="vite/client" />

import type { DesktopViewState, RecordingSummary } from "./model";

export type DemoPreset = "hero" | "recording" | "settings";

export function getDemoPreset(): DemoPreset | null {
  if (!import.meta.env.DEV || typeof window === "undefined") {
    return null;
  }
  const param = new URLSearchParams(window.location.search).get("demo");
  if (param === "hero" || param === "recording" || param === "settings") {
    return param;
  }
  return null;
}

const DEMO_RECORDINGS: RecordingSummary[] = [
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000001",
    title: "Architecture Sync — Metal ASR",
    created_at_ms: Date.UTC(2026, 11, 3, 14, 20),
    duration_ms: (28 * 60 + 14) * 1000,
    status: "ready",
    storage_bytes: Math.round(18.4 * 1024 * 1024),
    has_transcript: true,
    error_message: null,
  },
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000002",
    title: "Backend Interview · Rust",
    created_at_ms: Date.UTC(2026, 11, 2, 16, 45),
    duration_ms: (42 * 60 + 5) * 1000,
    status: "ready",
    storage_bytes: Math.round(27.1 * 1024 * 1024),
    has_transcript: true,
    error_message: null,
  },
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000003",
    title: "Product Standup",
    created_at_ms: Date.UTC(2026, 11, 2, 10, 0),
    duration_ms: (14 * 60 + 32) * 1000,
    status: "ready",
    storage_bytes: Math.round(9.2 * 1024 * 1024),
    has_transcript: true,
    error_message: null,
  },
  {
    conversation_id: "0194b1a0-1000-7000-8000-000000000004",
    title: "Design Review — Q4",
    created_at_ms: Date.UTC(2026, 11, 1, 13, 15),
    duration_ms: (19 * 60 + 47) * 1000,
    status: "ready",
    storage_bytes: Math.round(12.6 * 1024 * 1024),
    has_transcript: true,
    error_message: null,
  },
];

export function buildDemoState(preset: DemoPreset, tick = 0): DesktopViewState {
  const base: DesktopViewState = {
    revision: 1 + tick,
    stage: "result_ready",
    engine: {
      platform: "macos",
      server_found: true,
      server_path: "/opt/homebrew/bin/whisper-server",
      can_auto_download_engine: false,
      installed_models: ["base", "large_v3_turbo"],
      active_model_installed: true,
      download_progress: null,
      preflight_issues: [],
    },
    settings: {
      model_id: "large_v3_turbo",
      backend: "metal",
      language: "auto",
      transcription_mode: "live",
      custom_vocabulary: ["Kubernetes", "PostgreSQL", "Tauri", "whisper.cpp"],
      custom_binary_path: null,
      ui_language: "ru",
    },
    recording: null,
    processing: null,
    recordings: DEMO_RECORDINGS,
    selected_conversation_id: DEMO_RECORDINGS[0].conversation_id,
    recording_title: DEMO_RECORDINGS[0].title,
    turns: [
      {
        start_ms: 4_000,
        end_ms: 11_000,
        speaker: "You",
        track: "microphone",
        text: "Перенесли всю расшифровку на локальный whisper.cpp — задержки на Apple Metal упали до долей секунды.",
      },
      {
        start_ms: 12_000,
        end_ms: 21_000,
        speaker: "Other",
        track: "system",
        text: "Круто! А как разделяются спикеры без pyannote? В созвоне всегда хочется видеть кто что сказал.",
      },
      {
        start_ms: 22_000,
        end_ms: 34_000,
        speaker: "You",
        track: "microphone",
        text: "Микрофон и системный звук пишутся в две раздельные FLAC-дорожки: на macOS через ScreenCaptureKit, на Windows через WASAPI loopback, на Linux через PipeWire.",
      },
      {
        start_ms: 35_000,
        end_ms: 45_000,
        speaker: "Other",
        track: "system",
        text: "И плюс VAD вырезает тишину ещё до отправки в модель, поэтому ни галлюцинаций, ни лишней нагрузки на CPU нет.",
      },
      {
        start_ms: 46_000,
        end_ms: 56_000,
        speaker: "You",
        track: "microphone",
        text: "Да, и в Live-режиме весь транскрипт появляется уже через пару секунд после нажатия «Остановить».",
      },
    ],
    error_message: null,
  };

  if (preset === "recording") {
    const micWave = [18, 42, 68, 54, 77, 36, 12, 62, 84, 48, 29, 71];
    const sysWave = [8, 14, 52, 74, 41, 63, 22, 10, 49, 69, 34, 16];
    const micLevel = micWave[tick % micWave.length];
    const sysLevel = sysWave[(tick + 3) % sysWave.length];

    return {
      ...base,
      stage: "recording",
      recording: {
        conversation_id: "0194b1a0-1000-7000-8000-000000000099",
        elapsed_ms: 258_000 + tick * 100,
        microphone_active: micLevel > 20,
        system_active: sysLevel > 20,
        microphone_level: micLevel,
        system_level: sysLevel,
        live_turns: [
          {
            start_ms: 192_000,
            end_ms: 204_000,
            speaker: "Other",
            track: "system",
            text: "Проверяем WASAPI loopback на Windows и PipeWire monitor на Ubuntu — обе дорожки синхронизированы.",
          },
          {
            start_ms: 210_000,
            end_ms: 224_000,
            speaker: "You",
            track: "microphone",
            text: "Отлично, словарь терминов автоматически поправил Kubernetes, PostgreSQL и Tauri в тексте.",
          },
          {
            start_ms: 230_000,
            end_ms: 248_000,
            speaker: "Other",
            track: "system",
            text: "Готовы собирать кроссплатформенные релизы в GitHub Actions и выкладывать v0.1.0.",
          },
        ],
      },
    };
  }

  return base;
}
