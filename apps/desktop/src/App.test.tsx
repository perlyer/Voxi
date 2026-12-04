import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  getState: vi.fn(),
  startRecording: vi.fn(),
  stopRecording: vi.fn(),
  reTranscribe: vi.fn(),
  analyzeRecording: vi.fn(),
  batchAnalyzeUnanalyzed: vi.fn(),
  cancelBatch: vi.fn(),
  renameSpeaker: vi.fn(),
  startLlamaServer: vi.fn(),
  stopLlamaServer: vi.fn(),
  downloadLlamaModel: vi.fn(),
  testAiConnection: vi.fn(),
  getKnowledgeGraph: vi.fn(),
  askVoxi: vi.fn(),
  exportObsidian: vi.fn(),
  openDirectory: vi.fn(),
  selectRecording: vi.fn(),
  renameRecording: vi.fn(),
  deleteRecording: vi.fn(),
  copyTranscript: vi.fn(),
  copyAnalysis: vi.fn(),
  copyResultPath: vi.fn(),
  openResultFolder: vi.fn(),
  updateSettings: vi.fn(),
  downloadModel: vi.fn(),
  downloadEngine: vi.fn(),
  downloadSherpaEngine: vi.fn(),
  getStorageUsage: vi.fn(),
  deleteStorageItems: vi.fn(),
  cancelDownload: vi.fn(),
  checkPreflight: vi.fn(),
  copyDiagnostics: vi.fn(),
  openPermissionSettings: vi.fn(),
  checkUpdates: vi.fn(),
  openExternalUrl: vi.fn(),
  subscribeState: vi.fn(),
}));

vi.mock("./api", () => mocks);

import { App } from "./App";
import { installScrambleHover } from "./asciiFx";
import { AudioPlayer } from "./components/AudioPlayer";
import { SelectMenu } from "./components/SelectMenu";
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
      ai: {
        provider: "disabled",
        base_url: "http://127.0.0.1:11434/v1",
        model: "qwen3:8b",
        api_key: "",
        auto_analyze: false,
        analysis_preset: "auto",
        managed_gguf_path: null,
      },
      global_shortcut_enabled: true,
    },
    recording: null,
    processing: null,
    recordings: [],
    selected_conversation_id: null,
    recording_title: null,
    turns: [],
    analysis: null,
    audio_base_url: "http://127.0.0.1:41234/session-token",
    audio_tracks: { microphone: false, system: false },
    related_recordings: [],
    analyzing_conversation_id: null,
    batch_progress: null,
    llama: undefined,
    error_message: null,
    ...overrides,
  };
}

describe("App", () => {
  beforeEach(() => {
    Object.values(mocks).forEach((fn) => fn.mockReset());
    mocks.subscribeState.mockResolvedValue(() => {});
    mocks.checkUpdates.mockResolvedValue({
      current_version: "0.1.0",
      latest_version: "0.1.0",
      update_available: false,
      release_url: "https://github.com/perlyer/Voxi/releases",
      notes: null,
      error: null,
    });
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [],
      links: [],
    });
    mocks.getStorageUsage.mockResolvedValue([]);
    window.localStorage.clear();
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
            has_analysis: false,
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

  it("auto-opens onboarding on first unconfigured run and completes to ReadyView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        engine: {
          ...makeView().engine,
          active_model_installed: false,
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(
        screen.getByText("Локальный рекордер созвонов без облака"),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Далее →" }));
    expect(
      screen.getByText("Права доступа и движок Whisper"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Пропустить" }));
    expect(
      screen.getByRole("button", { name: "Начать запись" }),
    ).toBeInTheDocument();
    expect(window.localStorage.getItem("voxi.onboarding_completed")).toBe("1");
  });

  it("opens onboarding wizard manually from ReadyView", async () => {
    mocks.getState.mockResolvedValue(makeView());
    render(<App />);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Мастер установки" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Мастер установки" }));
    expect(
      screen.getByText("Локальный рекордер созвонов без облака"),
    ).toBeInTheDocument();
  });

  it("keeps sidebar BrandMark compact during processing stage", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "processing",
        processing: {
          conversation_id: "c1",
          stage_label: "Preparing audio...",
          completed_segments: 0,
          total_segments: 1,
          percent: 5,
        },
        recordings: [
          {
            conversation_id: "c1",
            title: "Запись 19:27",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 172_000,
            status: "processing",
            storage_bytes: 3_565_158,
            has_transcript: false,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );

    const { container } = render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Preparing audio...")).toBeInTheDocument();
    });

    const sidebarLogo = container.querySelector(".library-sidebar svg.brand-mark");
    expect(sidebarLogo).toHaveClass("brand-mark--compact", "brand-mark--mood-processing");
    expect(sidebarLogo).not.toHaveClass("brand-mark--stage");

    const stageLogo = container.querySelector(".screen svg.brand-mark");
    expect(stageLogo).toHaveClass("brand-mark--wide", "brand-mark--stage");
  });

  it("renders AI analysis tab and jumps to matching turn on key point click", async () => {
    const viewWithAnalysis = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Синк по Voxi",
      settings: {
        ...makeView().settings,
        ai: {
          ...makeView().settings.ai,
          provider: "local",
        },
      },
      recordings: [
        {
          conversation_id: "c1",
          title: "Синк по Voxi",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 95_000,
          status: "ready",
          storage_bytes: 256_000,
          has_transcript: true,
          has_analysis: true,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 2_000,
          end_ms: 10_000,
          speaker: "You",
          track: "microphone",
          text: "Начали с обсуждения рекордера",
        },
        {
          start_ms: 65_000,
          end_ms: 75_000,
          speaker: "Other",
          track: "system",
          text: "Решили добавить локальный ИИ-разбор",
        },
      ],
      analysis: {
        schema_version: 1,
        conversation_id: "c1",
        generated_at_ms: 1_700_000_100_000,
        model: "qwen2.5:3b",
        title: "Синк по Voxi",
        summary: "Договорились сделать лёгкий ИИ-разбор через Ollama.",
        key_points: [
          {
            timestamp_ms: 68_000,
            label: "Локальный ИИ",
            detail: "Добавляем клиент на reqwest.",
          },
        ],
        action_items: [
          { owner: "You", task: "Проверить работу с 3B-моделью" },
        ],
        entities: [{ kind: "project", name: "Voxi" }],
      },
    });
    mocks.getState.mockResolvedValue(viewWithAnalysis);

    const { container } = render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("tab", { name: "Разбор ИИ" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Разбор ИИ" }));
    expect(
      screen.getByText("Договорились сделать лёгкий ИИ-разбор через Ollama."),
    ).toBeInTheDocument();
    expect(screen.getByText("Проверить работу с 3B-моделью")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /\[01:08\]/ }));
    await waitFor(() => {
      const highlighted = container.querySelector(".transcript-list > li.is-highlighted");
      expect(highlighted).not.toBeNull();
      expect(highlighted).toHaveTextContent("Решили добавить локальный ИИ-разбор");
    });
  });

  it("lets the user configure AI provider in SettingsModal and saves it", async () => {
    const initial = makeView();
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({ settings: next }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "ИИ-разбор" }));
    fireEvent.click(screen.getByRole("button", { name: "Локальный сервер" }));
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    });
    expect(mocks.updateSettings.mock.calls[0][0].ai.provider).toBe("local");
    expect(mocks.updateSettings.mock.calls[0][0].ai.base_url).toBe(
      "http://127.0.0.1:11434/v1",
    );
  });

  it("checks for updates in System settings category", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.checkUpdates.mockResolvedValue({
      current_version: "0.1.0",
      latest_version: "0.2.0",
      update_available: true,
      release_url: "https://github.com/perlyer/Voxi/releases/tag/v0.2.0",
      notes: "Добавлен чат Ask Voxi",
      error: null,
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Система" }));
    fireEvent.click(screen.getByRole("button", { name: "Проверить обновления" }));

    await waitFor(() => {
      expect(mocks.checkUpdates).toHaveBeenCalledTimes(1);
    });
    expect(
      await screen.findByText("Доступна новая версия v0.2.0"),
    ).toBeInTheDocument();
    expect(screen.getByText("Добавлен чат Ask Voxi")).toBeInTheDocument();
  });

  it("changes transcription mode via custom SelectMenu and saves", async () => {
    const initial = makeView();
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({ settings: next }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("combobox", { name: "Режим транскрибации" }));
    fireEvent.click(
      screen.getByRole("option", { name: "После звонка (минимум нагрузки)" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    });
    expect(mocks.updateSettings.mock.calls[0][0].transcription_mode).toBe(
      "post_call",
    );
  });

  it("keeps Text node intact and restores button label immediately on pointerdown during scramble", async () => {
    vi.useFakeTimers();
    try {
      const cleanupFx = installScrambleHover(document);
      const onClicked = vi.fn();
      render(
        <button type="button" className="btn btn--primary" onClick={onClicked}>
          <span>Сохранить</span>
        </button>,
      );

      const btn = screen.getByRole("button", { name: "Сохранить" });
      const span = btn.querySelector("span")!;
      const initialTextNode = span.firstChild;

      fireEvent.pointerEnter(btn);
      vi.advanceTimersByTime(30);
      expect(span.firstChild).toBe(initialTextNode);

      fireEvent.pointerDown(btn);
      expect(span.textContent).toBe("Сохранить");
      expect(span.firstChild).toBe(initialTextNode);

      fireEvent.click(btn);
      expect(onClicked).toHaveBeenCalledTimes(1);
      cleanupFx();
    } finally {
      vi.useRealTimers();
    }
  });

  it("renders localized boot screen while state is loading", () => {
    window.localStorage.setItem("voxi.ui_language", "en");
    mocks.getState.mockReturnValue(new Promise(() => {}));

    render(<App />);
    expect(screen.getByText("Starting Voxi")).toBeInTheDocument();
    expect(screen.getByText("Local store and whisper.cpp")).toBeInTheDocument();
  });

  it("switches to Graph view, searches a node on demand, and opens recording", async () => {
    const viewWithRecordings = makeView({
      stage: "ready",
      recordings: [
        {
          conversation_id: "c1",
          title: "Архитектура Voxi",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          status: "completed",
          storage_bytes: 1024,
          has_transcript: true,
          has_analysis: true,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(viewWithRecordings);
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [
        { id: 1, kind: "project", name: "Apollo", conversation_count: 1 },
      ],
      conversations: [
        {
          conversation_id: "c1",
          title: "Архитектура релиза",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          summary: "Собрали локальный граф разговоров на SQLite FTS5.",
          has_analysis: true,
          entity_ids: [1],
        },
      ],
      links: [],
    });

    const { container } = render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("tab", { name: "Граф" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Граф" }));
    await waitFor(() => {
      expect(mocks.getKnowledgeGraph).toHaveBeenCalled();
    });

    // Inspector stays hidden until a node is selected.
    expect(container.querySelector(".graph-inspector")).toBeNull();

    const searchInput = screen.getByPlaceholderText("Поиск по графу…");
    fireEvent.focus(searchInput);
    fireEvent.change(searchInput, { target: { value: "Apollo" } });

    const optionBtn = await screen.findByRole("option", { name: /Apollo/ });
    fireEvent.click(optionBtn);

    expect(container.querySelector(".graph-inspector")).not.toBeNull();
    expect(
      screen.getByText("Собрали локальный граф разговоров на SQLite FTS5."),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Открыть запись" }));
    await waitFor(() => {
      expect(mocks.selectRecording).toHaveBeenCalledWith("c1");
    });
  });

  it("portals sidebar context menu to document.body without sidebar clipping", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "ready",
        recordings: [
          {
            conversation_id: "c1",
            title: "Звонок по проекту",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            storage_bytes: 512,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );

    const { container } = render(<App />);
    const itemBtn = await screen.findByRole("button", { name: /Звонок по проекту/ });
    fireEvent.contextMenu(itemBtn, { clientX: 250, clientY: 160 });

    const menu = screen.getByRole("menu");
    expect(menu).toBeInTheDocument();
    expect(container.querySelector(".library-sidebar")?.contains(menu)).toBe(false);
    expect(screen.getByRole("menuitem", { name: "Переименовать" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Удалить" })).toBeInTheDocument();
  });

  it("switches between Whisper and Sber GigaAM v3 engines in Settings", async () => {
    mocks.getState.mockResolvedValue(makeView());
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    expect(screen.getByText(/Podlodka Turbo RU/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Сбер GigaAM v3 (RU)" }));

    expect(screen.getByText(/GigaAM v3 RNN-T/)).toBeInTheDocument();
    expect(screen.getByText(/GigaAM v3 CTC/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Скачать sherpa-onnx/ })).toBeInTheDocument();
  });

  it("supports Cloud AI presets, live model picker, custom ID input, and GitHub link", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.testAiConnection.mockResolvedValue({
      ok: true,
      message: "Connected (2 models available)",
      models: ["anthropic/claude-opus-4", "google/gemini-2.5-pro"],
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    fireEvent.click(screen.getByRole("button", { name: /GitHub/i }));
    expect(mocks.openExternalUrl).toHaveBeenCalledWith("https://github.com/perlyer/Voxi");

    fireEvent.click(screen.getByRole("tab", { name: "ИИ-разбор" }));
    fireEvent.click(screen.getByRole("button", { name: "Локальный сервер" }));
    for (const label of ["Ollama", "LM Studio", "llama-server", "vLLM"]) {
      expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
    }
    fireEvent.click(screen.getByRole("button", { name: "vLLM" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("http://127.0.0.1:8000/v1");
    expect(screen.getByRole("combobox", { name: "Модель ИИ" })).toHaveTextContent("Qwen/Qwen3-8B");

    fireEvent.click(screen.getByRole("button", { name: "Облачный API" }));

    for (const label of [
      "OpenRouter",
      "OpenAI",
      "Claude",
      "Gemini",
      "DeepSeek",
      "xAI",
      "Groq",
      "Mistral",
    ]) {
      expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
    }

    fireEvent.click(screen.getByRole("button", { name: "xAI" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("https://api.x.ai/v1");
    expect(screen.getByRole("combobox", { name: "Модель ИИ" })).toHaveTextContent("grok-3-mini");

    fireEvent.click(screen.getByRole("button", { name: "Groq" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("https://api.groq.com/openai/v1");

    fireEvent.click(screen.getByRole("button", { name: "Mistral" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("https://api.mistral.ai/v1");

    fireEvent.click(screen.getByRole("button", { name: "OpenRouter" }));

    fireEvent.click(screen.getByRole("button", { name: "Загрузить список моделей от провайдера" }));
    await waitFor(() => {
      expect(screen.getByText("Connected (2 models available)")).toBeInTheDocument();
    });

    const modelCombo = screen.getByRole("combobox", { name: "Модель ИИ" });
    fireEvent.click(modelCombo);
    expect(screen.getByRole("option", { name: "anthropic/claude-opus-4" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("option", { name: "Указать модель вручную…" }));
    expect(screen.getByLabelText("ID модели вручную")).toBeInTheDocument();
  });

  it("opens Storage Cleanup dialog and requires confirmation before deleting items", async () => {
    const initial = makeView();
    mocks.getState.mockResolvedValue(initial);
    mocks.getStorageUsage.mockResolvedValue([
      {
        id: "model:base",
        kind: "model",
        label: "Base",
        bytes: 148 * 1024 * 1024,
        active: true,
      },
      {
        id: "model:small",
        kind: "model",
        label: "Small",
        bytes: 488 * 1024 * 1024,
        active: false,
      },
    ]);
    mocks.deleteStorageItems.mockResolvedValue(initial);

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    fireEvent.click(screen.getByRole("button", { name: "Очистить" }));
    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "Очистка моделей и движков" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Выбрать неактивные" }));
    fireEvent.click(screen.getByRole("button", { name: /^Удалить \(/ }));
    expect(mocks.deleteStorageItems).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Удалить" }));
    await waitFor(() => {
      expect(mocks.deleteStorageItems).toHaveBeenCalledWith(["model:small"]);
    });
  });

  it("pins download banner above scrollable settings and shows inline progress on active model button", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        engine: {
          ...makeView().engine,
          download_progress: {
            item: "Small",
            received_bytes: 244 * 1024 * 1024,
            total_bytes: 488 * 1024 * 1024,
          },
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    const pinned = document.querySelector(".download-banner--pinned");
    const content = document.querySelector(".settings-content");
    expect(pinned).not.toBeNull();
    expect(content?.contains(pinned)).toBe(false);
    expect(screen.getByRole("button", { name: "Загрузка… 50%" })).toBeInTheDocument();
  });

  it("renders dual-track AudioPlayer and Related Calls inside TranscriptView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "0194b1a0-1000-7000-8000-000000000001",
        recording_title: "Созвон по рекордеру",
        audio_tracks: { microphone: true, system: true },
        related_recordings: [
          {
            conversation_id: "0194b1a0-1000-7000-8000-000000000002",
            title: "Архитектура графа",
            created_at_ms: 1_700_000_100_000,
            duration_ms: 90_000,
            relation: "ai_related",
            reason: "Общая архитектура памяти",
          },
        ],
        recordings: [
          {
            conversation_id: "0194b1a0-1000-7000-8000-000000000001",
            title: "Созвон по рекордеру",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 45_000,
            status: "ready",
            storage_bytes: 4096,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 2_000,
            end_ms: 6_000,
            speaker: "You",
            track: "microphone",
            text: "Проверяем аудиоплеер",
          },
        ],
      }),
    );

    render(<App />);
    const player = await screen.findByRole("region", { name: "Аудиоплеер записи" });
    expect(player).toBeInTheDocument();

    const waveSlider = screen.getByRole("slider", { name: "Аудиоплеер записи" });
    expect(waveSlider).toHaveAttribute("aria-valuenow", "0");

    fireEvent.keyDown(waveSlider, { key: "ArrowRight" });
    expect(waveSlider).toHaveAttribute("aria-valuenow", "5000");

    const speedBtn = screen.getByRole("button", { name: "Скорость воспроизведения" });
    expect(speedBtn).toHaveTextContent("1×");
    fireEvent.click(speedBtn);
    expect(speedBtn).toHaveTextContent("1.25×");

    const muteYou = screen.getByRole("button", { name: "Выключить дорожку You" });
    fireEvent.click(muteYou);
    expect(screen.getByRole("button", { name: "Включить дорожку You" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Архитектура графа/ }));
    await waitFor(() => {
      expect(mocks.selectRecording).toHaveBeenCalledWith(
        "0194b1a0-1000-7000-8000-000000000002",
      );
    });
  });

  it("supports Hide unanalyzed filter and Analyze with AI action inside GraphView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "ready",
        settings: {
          ...makeView().settings,
          ai: {
            ...makeView().settings.ai,
            provider: "local",
          },
        },
        recordings: [
          {
            conversation_id: "c-analyzed",
            title: "Разобранный созвон",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 60_000,
            status: "ready",
            storage_bytes: 1024,
            has_transcript: true,
            has_analysis: true,
            error_message: null,
          },
          {
            conversation_id: "c-raw",
            title: "Черновик без разбора",
            created_at_ms: 1_700_000_050_000,
            duration_ms: 40_000,
            status: "ready",
            storage_bytes: 1024,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [
        {
          conversation_id: "c-analyzed",
          title: "Разобранный созвон",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          summary: "Саммари готово.",
          has_analysis: true,
          entity_ids: [],
        },
        {
          conversation_id: "c-raw",
          title: "Черновик без разбора",
          created_at_ms: 1_700_000_050_000,
          duration_ms: 40_000,
          summary: null,
          has_analysis: false,
          entity_ids: [],
        },
      ],
      links: [],
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("tab", { name: "Граф" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("tab", { name: "Граф" }));

    await waitFor(() => {
      expect(screen.getByText(/2 созвонов/)).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText("Поиск по графу…");
    fireEvent.focus(searchInput);
    fireEvent.change(searchInput, { target: { value: "Черновик" } });
    fireEvent.click(await screen.findByRole("option", { name: /Черновик без разбора/ }));

    fireEvent.click(screen.getByRole("button", { name: "Разобрать с ИИ" }));
    await waitFor(() => {
      expect(mocks.analyzeRecording).toHaveBeenCalledWith("c-raw");
    });

    const hideBtn = screen.getByRole("button", { name: "Скрыть неразобранные" });
    fireEvent.click(hideBtn);
    await waitFor(() => {
      expect(screen.getByText(/1 созвонов/)).toBeInTheDocument();
    });
  });

  it("supports Ask Voxi via dedicated sidebar button without Tasks screen", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c-target",
        recording_title: "Созвон по рекордеру",
        settings: {
          ...makeView().settings,
          ai: {
            ...makeView().settings.ai,
            provider: "local",
          },
        },
        recordings: [
          {
            conversation_id: "c-target",
            title: "Созвон по рекордеру",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 90_000,
            status: "ready",
            storage_bytes: 2048,
            has_transcript: true,
            has_analysis: true,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 40_000,
            end_ms: 46_000,
            speaker: "You",
            track: "microphone",
            text: "Стримим PCM WAV по HTTP 206",
          },
        ],
      }),
    );
    mocks.askVoxi.mockResolvedValue({
      answer: "Решили стримить декодированный WAV через localhost.",
      citations: [
        {
          conversation_id: "c-target",
          title: "Созвон по рекордеру",
          timestamp_ms: 42_000,
          quote: "Стримим PCM WAV по HTTP 206",
        },
      ],
      model: "qwen3:8b",
    });

    render(<App />);
    const askBtn = await screen.findByRole("button", { name: "Спроси Voxi" });
    expect(screen.queryByRole("tab", { name: "Задачи" })).not.toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "Спроси" })).not.toBeInTheDocument();

    fireEvent.click(askBtn);

    const askInput = screen.getByPlaceholderText(
      "Что обсуждали про архитектуру, дедлайны или задачи?..",
    );
    fireEvent.change(askInput, { target: { value: "Как починили аудио?" } });
    fireEvent.click(screen.getByRole("button", { name: "Спросить" }));

    await waitFor(() => {
      expect(
        screen.getByText("Решили стримить декодированный WAV через localhost."),
      ).toBeInTheDocument();
    });
    expect(mocks.askVoxi).toHaveBeenCalledWith("Как починили аудио?", null, []);

    fireEvent.click(
      screen.getByRole("button", { name: /Стримим PCM WAV по HTTP 206/ }),
    );
    expect(
      await screen.findByRole("tab", { name: /Транскрипт/ }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Спроси Voxi" }));
    fireEvent.click(await screen.findByRole("button", { name: "Закрыть" }));
    expect(
      await screen.findByRole("tab", { name: /Транскрипт/ }),
    ).toBeInTheDocument();
  });

  it("syncs late-loading Other audio track to active microphone playback position", async () => {
    const { container } = render(
      <AudioPlayer
        conversationId="c-dual"
        audioBaseUrl="http://127.0.0.1:12345/tok"
        audioTracks={{ microphone: true, system: true }}
        durationMs={120_000}
        seekRequest={null}
        uiLanguage="ru"
      />,
    );

    const audios = container.querySelectorAll("audio");
    expect(audios).toHaveLength(2);
    const micEl = audios[0] as HTMLAudioElement;
    const sysEl = audios[1] as HTMLAudioElement;

    let micReadyState = 1;
    let micPaused = true;
    let micTime = 0;
    let sysReadyState = 0;
    let sysPaused = true;
    let sysTime = 0;

    const micPlay = vi.fn().mockImplementation(async () => {
      micPaused = false;
    });
    const sysPlay = vi.fn().mockImplementation(async () => {
      if (sysReadyState < 1) {
        throw new Error("not loaded yet");
      }
      sysPaused = false;
    });

    Object.defineProperties(micEl, {
      readyState: { get: () => micReadyState, configurable: true },
      duration: { get: () => 120, configurable: true },
      paused: { get: () => micPaused, configurable: true },
      currentTime: {
        get: () => micTime,
        set: (v: number) => {
          micTime = v;
        },
        configurable: true,
      },
    });
    micEl.play = micPlay;
    micEl.pause = vi.fn(() => {
      micPaused = true;
    });

    Object.defineProperties(sysEl, {
      readyState: { get: () => sysReadyState, configurable: true },
      duration: { get: () => (sysReadyState >= 1 ? 120 : Number.NaN), configurable: true },
      paused: { get: () => sysPaused, configurable: true },
      currentTime: {
        get: () => sysTime,
        set: (v: number) => {
          sysTime = v;
        },
        configurable: true,
      },
    });
    sysEl.play = sysPlay;
    sysEl.pause = vi.fn(() => {
      sysPaused = true;
    });

    fireEvent.loadedMetadata(micEl);
    fireEvent.click(screen.getByRole("button", { name: "Воспроизвести" }));

    await waitFor(() => {
      expect(micPlay).toHaveBeenCalled();
    });
    micTime = 42;
    fireEvent.timeUpdate(micEl);

    sysPlay.mockClear();
    sysReadyState = 1;
    fireEvent.loadedMetadata(sysEl);

    await waitFor(() => {
      expect(sysTime).toBe(42);
      expect(sysPlay).toHaveBeenCalledTimes(1);
    });
  });

  it("opens top ASR speech model dropdown, switches installed model, and jumps to Speech settings", async () => {
    const initial = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Созвон",
      engine: {
        ...makeView().engine,
        installed_models: ["base", "large_v3_turbo", "giga_am_v3_e2e_rnnt"],
      },
      recordings: [
        {
          conversation_id: "c1",
          title: "Созвон",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 15_000,
          status: "ready",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) => ({
      ...initial,
      revision: 2,
      settings: next,
    }));

    render(<App />);
    const asrTrigger = await screen.findByRole("button", {
      name: "Выбор модели распознавания",
    });
    fireEvent.click(asrTrigger);

    const gigaOption = await screen.findByRole("menuitemradio", {
      name: /GigaAM v3 RNN-T/,
    });
    fireEvent.click(gigaOption);

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          asr_engine: "giga_am",
          model_id: "giga_am_v3_e2e_rnnt",
        }),
      );
    });

    fireEvent.click(asrTrigger);
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Настройки речи и моделей…" }),
    );

    expect(
      await screen.findByRole("dialog", { name: "Настройки Voxi" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Распознавание" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("opens bottom Ask AI model drop-up menu, picks a model, and jumps directly to AI settings", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Созвон",
        settings: {
          ...makeView().settings,
          ai: {
            ...makeView().settings.ai,
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
          },
        },
        recordings: [
          {
            conversation_id: "c1",
            title: "Созвон",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 15_000,
            status: "ready",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );
    mocks.testAiConnection.mockResolvedValue({
      ok: true,
      message: "Connected",
      models: ["qwen3:8b", "gemma3:12b"],
    });
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({
        revision: 2,
        stage: "result_ready",
        selected_conversation_id: "c1",
        settings: next,
      }),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Спроси Voxi" }));

    const modelTrigger = await screen.findByRole("button", {
      name: "Выбор модели ИИ",
    });
    fireEvent.click(modelTrigger);

    await waitFor(() => {
      expect(mocks.testAiConnection).toHaveBeenCalledTimes(1);
    });

    const gemmaItem = await screen.findByRole("menuitemradio", {
      name: "gemma3:12b",
    });
    fireEvent.click(gemmaItem);

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          ai: expect.objectContaining({
            model: "gemma3:12b",
          }),
        }),
      );
    });

    fireEvent.click(modelTrigger);
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Настройки ИИ…" }),
    );

    expect(
      await screen.findByRole("dialog", { name: "Настройки Voxi" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "ИИ-разбор" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("colors waveform bars orange and white for Russian speaker labels", () => {
    const { container } = render(
      <AudioPlayer
        conversationId="c-ru"
        audioBaseUrl="http://127.0.0.1:41234/token"
        audioTracks={{ microphone: true, system: true }}
        durationMs={20_000}
        seekRequest={null}
        turns={[
          {
            start_ms: 0,
            end_ms: 9_000,
            speaker: "Я",
            text: "Проверка своей речи",
            track: "microphone",
          },
          {
            start_ms: 10_000,
            end_ms: 19_000,
            speaker: "Собеседник 1",
            text: "Проверка речи собеседника",
            track: "system",
          },
        ]}
      />,
    );

    const youBars = container.querySelectorAll(".audio-wave__bar.is-you");
    const otherBars = container.querySelectorAll(".audio-wave__bar.is-other");
    expect(youBars.length).toBeGreaterThan(0);
    expect(otherBars.length).toBeGreaterThan(0);
  });

  it("renames a speaker inline across the transcript", async () => {
    const baseView = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Встреча",
      recordings: [
        {
          conversation_id: "c1",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 60_000,
          status: "completed",
          title: "Встреча",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 3_000,
          speaker: "Я",
          text: "Привет!",
          track: "microphone",
        },
        {
          start_ms: 3_500,
          end_ms: 7_000,
          speaker: "Собеседник 1",
          text: "Привет, всё готово.",
          track: "system",
        },
      ],
    });
    mocks.getState.mockResolvedValue(baseView);
    mocks.renameSpeaker.mockResolvedValue({
      ...baseView,
      revision: 2,
      turns: baseView.turns.map((t) =>
        t.speaker === "Собеседник 1" ? { ...t, speaker: "Анна" } : t,
      ),
    });

    render(<App />);
    const speakerBtn = (
      await screen.findAllByRole("button", {
        name: "Собеседник 1",
      })
    )[1];
    fireEvent.click(speakerBtn);

    const input = await screen.findByRole("textbox", {
      name: "Сохранить имя",
    });
    fireEvent.change(input, { target: { value: "Анна" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(mocks.renameSpeaker).toHaveBeenCalledWith(
        "c1",
        "Собеседник 1",
        "Анна",
      );
    });
  });

  it("passes selected AI analysis preset when launching analysis", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:8080/v1",
            model: "qwen3-4b",
            api_key: "",
            auto_analyze: false,
            analysis_preset: "auto",
          },
        },
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Дейли",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я",
            text: "Сегодня закрываю релиз.",
            track: "microphone",
          },
        ],
      }),
    );
    mocks.analyzeRecording.mockResolvedValue(makeView({ stage: "result_ready" }));

    render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: "Разбор ИИ" }));

    const presetSelect = await screen.findByRole("combobox", {
      name: "Фокус разбора",
    });
    fireEvent.click(presetSelect);
    fireEvent.click(
      await screen.findByRole("option", { name: "Дейли / стендап" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Разобрать сейчас" }));

    await waitFor(() => {
      expect(mocks.analyzeRecording).toHaveBeenCalledWith("c1", "daily");
    });
  });

  it("supports batch archive analysis and cancel in GraphView", async () => {
    const viewWithLocalAi = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      settings: {
        ...makeView().settings,
        ai: {
          provider: "local",
          base_url: "http://127.0.0.1:8080/v1",
          model: "qwen3-4b",
          api_key: "",
          auto_analyze: false,
        },
      },
      recordings: [
        {
          conversation_id: "c1",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 60_000,
          status: "completed",
          title: "Call 1",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
        {
          conversation_id: "c2",
          created_at_ms: 1_710_000_050_000,
          duration_ms: 60_000,
          status: "completed",
          title: "Call 2",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(viewWithLocalAi);
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [
        {
          conversation_id: "c1",
          title: "Call 1",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 60_000,
          has_analysis: false,
          summary: "",
          entity_ids: [],
        },
        {
          conversation_id: "c2",
          title: "Call 2",
          created_at_ms: 1_710_000_050_000,
          duration_ms: 60_000,
          has_analysis: false,
          summary: "",
          entity_ids: [],
        },
      ],
      links: [],
    });
    mocks.batchAnalyzeUnanalyzed.mockResolvedValue({
      ...viewWithLocalAi,
      revision: 2,
      batch_progress: {
        completed: 1,
        total: 2,
        failed: 0,
        current_title: "Call 2",
      },
    });
    mocks.cancelBatch.mockResolvedValue(viewWithLocalAi);

    render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: "Граф" }));

    const batchBtn = await screen.findByRole("button", {
      name: "Разобрать все (2)",
    });
    fireEvent.click(batchBtn);

    await waitFor(() => {
      expect(mocks.batchAnalyzeUnanalyzed).toHaveBeenCalledTimes(1);
    });

    const stopBtn = await screen.findByRole("button", { name: "Остановить" });
    fireEvent.click(stopBtn);
    await waitFor(() => {
      expect(mocks.cancelBatch).toHaveBeenCalledTimes(1);
    });
  });

  it("exposes managed llama.cpp controls and global shortcut toggle in Settings", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          global_shortcut_enabled: true,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:8080/v1",
            model: "qwen3-4b",
            api_key: "",
            auto_analyze: false,
            analysis_preset: "auto",
            managed_gguf_path: "/tmp/models/qwen3-4b.gguf",
          },
        },
        llama: {
          server_found: true,
          server_path: "/opt/homebrew/bin/llama-server",
          running: false,
          base_url: "http://127.0.0.1:8080/v1",
          active_model_path: "/tmp/models/qwen3-4b.gguf",
          active_model_name: "qwen3-4b.gguf",
          last_error: null,
          installed_models: [
            {
              name: "qwen3-4b.gguf",
              path: "/tmp/models/qwen3-4b.gguf",
              size_bytes: 2_381 * 1024 * 1024,
            },
          ],
          catalog: [
            {
              id: "qwen3_4b",
              name: "Qwen3 4B",
              filename: "Qwen3-4B-Q4_K_M.gguf",
              url: "https://huggingface.co/example/Qwen3-4B-Q4_K_M.gguf",
              size_mb: 2381,
              summary: "Быстрая локальная модель",
            },
          ],
        },
      }),
    );
    mocks.startLlamaServer.mockResolvedValue(makeView());
    mocks.downloadLlamaModel.mockResolvedValue(makeView());

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));

    fireEvent.click(await screen.findByRole("tab", { name: "ИИ-разбор" }));
    expect(await screen.findByText("Встроенный движок llama.cpp")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Запустить llama-server" }));
    await waitFor(() => {
      expect(mocks.startLlamaServer).toHaveBeenCalledWith(
        "/tmp/models/qwen3-4b.gguf",
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "Скачать (2381 МБ)" }));
    expect(mocks.downloadLlamaModel).toHaveBeenCalledWith("qwen3_4b");

    fireEvent.click(screen.getByRole("tab", { name: "Интерфейс" }));
    expect(
      await screen.findByRole("checkbox", {
        name: /Глобальная клавиша записи/i,
      }),
    ).toBeChecked();
  });

  it("filters sidebar recordings by search and renders AI-analyzed indicator", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Архитектура QTrader",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: true,
            error_message: null,
          },
          {
            conversation_id: "c2",
            created_at_ms: 1_710_000_050_000,
            duration_ms: 45_000,
            status: "completed",
            title: "Ежедневный дейли",
            storage_bytes: 90_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );

    render(<App />);
    expect(await screen.findByLabelText("Есть ИИ-разбор")).toBeInTheDocument();

    const filterInput = screen.getByRole("searchbox", {
      name: "Поиск по записям…",
    });
    fireEvent.change(filterInput, { target: { value: "дейли" } });
    expect(screen.queryByText("Архитектура QTrader")).not.toBeInTheDocument();
    expect(screen.getByText("Ежедневный дейли")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Очистить поиск" }));
    expect(screen.getByText("Архитектура QTrader")).toBeInTheDocument();
  });

  it("filters transcript turns with speaker chips and resets on All", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Созвон",
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Созвон",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я",
            text: "Первая моя фраза",
            track: "microphone",
          },
          {
            start_ms: 3_000,
            end_ms: 5_000,
            speaker: "Анна",
            text: "Ответ от Анны",
            track: "system",
          },
        ],
      }),
    );

    render(<App />);
    const group = await screen.findByRole("group", {
      name: "Фильтр по спикеру",
    });
    expect(group).toBeInTheDocument();

    const annaFilterBtn = group.querySelectorAll("button")[2];
    fireEvent.click(annaFilterBtn);
    expect(screen.queryByText("Первая моя фраза")).not.toBeInTheDocument();
    expect(screen.getByText("Ответ от Анны")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Все" }));
    expect(screen.getByText("Первая моя фраза")).toBeInTheDocument();
  });

  it("opens Ask Voxi pre-scoped to the current call from TranscriptView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Текущий созвон",
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
            api_key: "",
            auto_analyze: false,
          },
        },
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Текущий созвон",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я",
            text: "Обсуждаем релиз.",
            track: "microphone",
          },
        ],
      }),
    );

    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Спросить по звонку" }),
    );

    const currentScopeBtn = await screen.findByRole("button", {
      name: "Текущий: Текущий созвон",
    });
    expect(currentScopeBtn).toHaveAttribute("aria-pressed", "true");
  });

  it("handles global ArrowRight / Space shortcuts in AudioPlayer except inside inputs", () => {
    render(
      <div>
        <input aria-label="Поле" />
        <AudioPlayer
          conversationId="c-keys"
          audioBaseUrl="http://127.0.0.1:41234/token"
          audioTracks={{ microphone: true, system: false }}
          durationMs={30_000}
          seekRequest={null}
          uiLanguage="ru"
        />
      </div>,
    );

    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByText("00:05")).toBeInTheDocument();

    const input = screen.getByRole("textbox", { name: "Поле" });
    fireEvent.keyDown(input, { key: "ArrowRight" });
    expect(screen.getByText("00:05")).toBeInTheDocument();
  });

  it("hides llama.cpp card on Ollama preset and collapses local API key", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
            api_key: "",
            auto_analyze: false,
          },
        },
        llama: {
          server_found: true,
          server_path: "/opt/homebrew/bin/llama-server",
          running: false,
          base_url: "http://127.0.0.1:8080/v1",
          active_model_path: null,
          active_model_name: null,
          last_error: null,
          installed_models: [],
          catalog: [],
        },
      }),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(await screen.findByRole("tab", { name: "ИИ-разбор" }));

    expect(
      screen.queryByText("Встроенный движок llama.cpp"),
    ).not.toBeInTheDocument();
    expect(screen.queryByLabelText("API-ключ")).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Указать API-ключ (опционально)" }),
    );
    expect(screen.getByLabelText("API-ключ")).toBeInTheDocument();
  });

  it("clamps SelectMenu popover inside the viewport for long model names", async () => {
    const longName =
      "hf.co/huihui-ai/Huihui-Qwen3.8-27B-abliterated-GGUF:UD-Q4_K_XL";
    const origInnerWidth = window.innerWidth;
    Object.defineProperty(window, "innerWidth", {
      configurable: true,
      writable: true,
      value: 800,
    });

    try {
      render(
        <SelectMenu
          ariaLabel="Модель ИИ"
          value="qwen3:8b"
          options={[
            { value: "qwen3:8b", label: "qwen3:8b" },
            { value: longName, label: longName },
          ]}
          onChange={() => {}}
        />,
      );

      const trigger = screen.getByRole("combobox", { name: "Модель ИИ" });
      trigger.getBoundingClientRect = () =>
        ({
          left: 620,
          right: 780,
          top: 200,
          bottom: 236,
          width: 160,
          height: 36,
          x: 620,
          y: 200,
          toJSON: () => {},
        }) as DOMRect;

      fireEvent.click(trigger);

      const listbox = await screen.findByRole("listbox", { name: "Модель ИИ" });
      const leftPx = parseFloat(listbox.style.left);
      const widthPx = parseFloat(listbox.style.width);
      expect(leftPx + widthPx).toBeLessThanOrEqual(800 - 8);
      expect(
        screen.getByRole("option", { name: longName }),
      ).toHaveAttribute("title", longName);
    } finally {
      Object.defineProperty(window, "innerWidth", {
        configurable: true,
        writable: true,
        value: origInnerWidth,
      });
    }
  });
});
