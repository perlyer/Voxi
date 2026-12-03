import type { ModelId, ResultPathKind } from "./model";

export type UiLang = "ru" | "en";

export function resolveUiLang(code: string | null | undefined): UiLang {
  return code === "en" ? "en" : "ru";
}

export interface UiStrings {
  booting: string;
  defaultError: string;
  sidebar: {
    sidebarLabel: string;
    recordingsLabel: string;
    settingsTooltip: string;
    deletePrompt: string;
    deleteBtn: string;
    cancelBtn: string;
    renameBtn: string;
    newRecording: string;
    settings: string;
  };
  ready: {
    screenLabel: string;
    subtitle: string;
    setupHintPrefix: string;
    setupHintLink: string;
    startRecording: string;
    settings: string;
  };
  recording: {
    screenLabel: string;
    status: string;
    liveSuffix: string;
    microphone: string;
    systemAudio: string;
    active: string;
    silent: string;
    liveFeedLabel: string;
    liveFeedTitle: string;
    liveFeedEmpty: string;
    stop: string;
  };
  processing: {
    screenLabel: string;
    localWhisper: string;
    segmentProgress: (done: number, total: number) => string;
  };
  failure: {
    screenLabel: string;
    label: string;
    newRecording: string;
    settings: string;
  };
  transcript: {
    screenLabel: string;
    titlePlaceholder: string;
    saveTitleLabel: string;
    toolbarLabel: string;
    transcribe: string;
    reTranscribe: string;
    reTranscribeTooltipReady: string;
    reTranscribeTooltipSetup: string;
    copyLabel: string;
    copyTitle: string;
    copied: string;
    openFolder: string;
    searchPlaceholder: string;
    searchCount: (shown: number, total: number) => string;
    clearSearch: string;
    emptyRecorded: string;
    emptyNoSpeech: string;
    transcribeNow: string;
    setupWhisper: string;
    noSearchResults: (query: string) => string;
    copyPathLabel: string;
    copyPathTitle: string;
    copyPathMenuLabel: string;
    copyPathChoices: Record<ResultPathKind, string>;
  };
  settings: {
    dialogLabel: string;
    title: string;
    closeLabel: string;
    closeTitle: string;
    downloading: (item: string) => string;
    cancelDownload: string;
    engineHeading: string;
    engineFound: (path: string | null) => string;
    engineNotFound: string;
    downloadCpu: string;
    downloadCuda: string;
    customPathLabel: string;
    customPathPlaceholderAuto: string;
    modelHeading: string;
    modelMb: string;
    modelSummary: Record<ModelId, string>;
    activeBadge: string;
    selectBtn: string;
    downloadBtn: string;
    modeLabel: string;
    modeLive: string;
    modePostCall: string;
    languageLabel: string;
    autoDetect: string;
    backendLabel: string;
    backendAutoMac: string;
    backendAutoOther: string;
    backendMetal: string;
    backendCuda: string;
    backendCpu: string;
    vocabLabel: string;
    checkEnv: string;
    diagnostics: string;
    diagnosticsTitle: string;
    save: string;
  };
}

const RU: UiStrings = {
  booting: "Запуск Voxi",
  defaultError: "Произошла ошибка.",
  sidebar: {
    sidebarLabel: "Библиотека записей",
    recordingsLabel: "Записи",
    settingsTooltip: "Настройки Whisper",
    deletePrompt: "Удалить запись?",
    deleteBtn: "Удалить",
    cancelBtn: "Отмена",
    renameBtn: "Переименовать",
    newRecording: "Новая запись",
    settings: "Настройки",
  },
  ready: {
    screenLabel: "Готов к записи",
    subtitle: "Локальная запись микрофона и системного звука с расшифровкой на вашем ПК.",
    setupHintPrefix: "Запись работает сразу, а для расшифровки речи ",
    setupHintLink: "настройте локальный Whisper",
    startRecording: "Начать запись",
    settings: "Настройки",
  },
  recording: {
    screenLabel: "Идёт запись",
    status: "Запись",
    liveSuffix: "· Live Whisper",
    microphone: "Микрофон",
    systemAudio: "Системный звук",
    active: "слышит",
    silent: "тишина",
    liveFeedLabel: "Живая расшифровка",
    liveFeedTitle: "Live-расшифровка",
    liveFeedEmpty: "Речь распознаётся автоматически во время пауз…",
    stop: "Остановить",
  },
  processing: {
    screenLabel: "Обработка записи",
    localWhisper: "Локальный Whisper",
    segmentProgress: (done, total) => `Фрагмент ${done} из ${total}`,
  },
  failure: {
    screenLabel: "Ошибка",
    label: "Ошибка",
    newRecording: "Новая запись",
    settings: "Настройки",
  },
  transcript: {
    screenLabel: "Расшифровка",
    titlePlaceholder: "Название записи",
    saveTitleLabel: "Сохранить название",
    toolbarLabel: "Действия с диалогом",
    transcribe: "Расшифровать",
    reTranscribe: "Перетранскрибировать",
    reTranscribeTooltipReady: "Распознать текущей моделью Whisper",
    reTranscribeTooltipSetup: "Настроить Whisper для расшифровки",
    copyLabel: "Скопировать диалог",
    copyTitle: "Скопировать Markdown",
    copied: "Скопировано",
    openFolder: "Открыть папку записи",
    searchPlaceholder: "Поиск по расшифровке…",
    searchCount: (shown, total) => `${shown} из ${total}`,
    clearSearch: "Очистить поиск",
    emptyRecorded:
      "Аудиодорожки сохранены локально. Настройте Whisper и нажмите «Расшифровать».",
    emptyNoSpeech: "Речь не обнаружена или расшифровка ещё не выполнялась.",
    transcribeNow: "Расшифровать сейчас",
    setupWhisper: "Настроить Whisper",
    noSearchResults: (q) => `Ничего не найдено по запросу «${q}».`,
    copyPathLabel: "Скопировать путь",
    copyPathTitle: "Скопировать путь",
    copyPathMenuLabel: "Какой путь скопировать",
    copyPathChoices: {
      markdown: "Путь к transcript.md",
      json: "Путь к transcript.json",
      microphone: "Путь к microphone.flac",
      system: "Путь к system.flac",
      folder: "Путь к папке записи",
    },
  },
  settings: {
    dialogLabel: "Настройки Voxi",
    title: "Настройки локального Whisper",
    closeLabel: "Закрыть настройки",
    closeTitle: "Закрыть (Esc)",
    downloading: (item) => `Загрузка: ${item}`,
    cancelDownload: "Отменить загрузку",
    engineHeading: "1. Движок whisper.cpp",
    engineFound: (path) => `Найден: ${path ?? ""}`,
    engineNotFound: "Сервер распознавания не найден.",
    downloadCpu: "Скачать whisper.cpp CPU (9 МБ)",
    downloadCuda: "Скачать whisper.cpp NVIDIA CUDA (685 МБ)",
    customPathLabel: "Свой путь к whisper-server (опционально)",
    customPathPlaceholderAuto: "Оставьте пустым для автопоиска",
    modelHeading: "2. Модель распознавания",
    modelMb: "МБ",
    modelSummary: {
      base: "Быстрая, работает на любом CPU",
      small: "Баланс скорости и точности",
      large_v3_turbo: "Максимальная точность (Metal / NVIDIA CUDA)",
    },
    activeBadge: "Активна",
    selectBtn: "Выбрать",
    downloadBtn: "Скачать",
    modeLabel: "Режим транскрибации",
    modeLive: "Live (1–2 с после стопа)",
    modePostCall: "После звонка (минимум нагрузки)",
    languageLabel: "Язык речи",
    autoDetect: "Автоопределение",
    backendLabel: "Ускорение (Backend)",
    backendAutoMac: "Авто (Metal GPU)",
    backendAutoOther: "Авто (GPU если доступен)",
    backendMetal: "Apple Metal",
    backendCuda: "NVIDIA CUDA",
    backendCpu: "Только CPU",
    vocabLabel: "Словарь терминов (через запятую)",
    checkEnv: "Проверить окружение",
    diagnostics: "Диагностика",
    diagnosticsTitle: "Скопировать отчёт диагностики в буфер обмена",
    save: "Сохранить настройки",
  },
};

const EN: UiStrings = {
  booting: "Starting Voxi",
  defaultError: "Something went wrong.",
  sidebar: {
    sidebarLabel: "Recordings library",
    recordingsLabel: "Recordings",
    settingsTooltip: "Whisper Settings",
    deletePrompt: "Delete recording?",
    deleteBtn: "Delete",
    cancelBtn: "Cancel",
    renameBtn: "Rename",
    newRecording: "New Recording",
    settings: "Settings",
  },
  ready: {
    screenLabel: "Ready to record",
    subtitle:
      "Record your microphone and system audio locally with on-device transcription.",
    setupHintPrefix: "Recording works out of the box. For transcription, ",
    setupHintLink: "configure local Whisper",
    startRecording: "Start Recording",
    settings: "Settings",
  },
  recording: {
    screenLabel: "Recording in progress",
    status: "Recording",
    liveSuffix: "· Live Whisper",
    microphone: "Microphone",
    systemAudio: "System Audio",
    active: "active",
    silent: "silent",
    liveFeedLabel: "Live transcript",
    liveFeedTitle: "Live Transcript",
    liveFeedEmpty: "Speech is transcribed automatically during pauses…",
    stop: "Stop",
  },
  processing: {
    screenLabel: "Processing recording",
    localWhisper: "Local Whisper",
    segmentProgress: (done, total) => `Segment ${done} of ${total}`,
  },
  failure: {
    screenLabel: "Error",
    label: "Error",
    newRecording: "New Recording",
    settings: "Settings",
  },
  transcript: {
    screenLabel: "Transcript",
    titlePlaceholder: "Recording title",
    saveTitleLabel: "Save title",
    toolbarLabel: "Transcript actions",
    transcribe: "Transcribe",
    reTranscribe: "Re-transcribe",
    reTranscribeTooltipReady: "Transcribe with the active Whisper model",
    reTranscribeTooltipSetup: "Configure Whisper to transcribe",
    copyLabel: "Copy transcript",
    copyTitle: "Copy Markdown",
    copied: "Copied",
    openFolder: "Open recording folder",
    searchPlaceholder: "Search transcript…",
    searchCount: (shown, total) => `${shown} of ${total}`,
    clearSearch: "Clear search",
    emptyRecorded:
      "Audio tracks are saved locally. Configure Whisper and click Transcribe.",
    emptyNoSpeech: "No speech detected or not transcribed yet.",
    transcribeNow: "Transcribe now",
    setupWhisper: "Setup Whisper",
    noSearchResults: (q) => `No matches for “${q}”.`,
    copyPathLabel: "Copy path",
    copyPathTitle: "Copy path",
    copyPathMenuLabel: "Choose path to copy",
    copyPathChoices: {
      markdown: "Copy transcript.md path",
      json: "Copy transcript.json path",
      microphone: "Copy microphone.flac path",
      system: "Copy system.flac path",
      folder: "Copy folder path",
    },
  },
  settings: {
    dialogLabel: "Voxi Settings",
    title: "Local Whisper Settings",
    closeLabel: "Close settings",
    closeTitle: "Close (Esc)",
    downloading: (item) => `Downloading: ${item}`,
    cancelDownload: "Cancel download",
    engineHeading: "1. whisper.cpp Engine",
    engineFound: (path) => `Detected: ${path ?? ""}`,
    engineNotFound: "Speech engine not found.",
    downloadCpu: "Download whisper.cpp CPU (9 MB)",
    downloadCuda: "Download whisper.cpp NVIDIA CUDA (685 MB)",
    customPathLabel: "Custom whisper-server path (optional)",
    customPathPlaceholderAuto: "Leave empty for auto-detection",
    modelHeading: "2. Whisper Model",
    modelMb: "MB",
    modelSummary: {
      base: "Fastest on any CPU",
      small: "Balanced speed and accuracy",
      large_v3_turbo: "Best accuracy (Apple Metal / NVIDIA CUDA)",
    },
    activeBadge: "Active",
    selectBtn: "Select",
    downloadBtn: "Download",
    modeLabel: "Transcription Mode",
    modeLive: "Live (1–2s after Stop)",
    modePostCall: "Post-call (zero load during call)",
    languageLabel: "Speech Language",
    autoDetect: "Auto-detect",
    backendLabel: "Acceleration (Backend)",
    backendAutoMac: "Auto (Metal GPU)",
    backendAutoOther: "Auto (GPU if available)",
    backendMetal: "Apple Metal",
    backendCuda: "NVIDIA CUDA",
    backendCpu: "CPU only",
    vocabLabel: "Custom Vocabulary (comma-separated)",
    checkEnv: "Check Environment",
    diagnostics: "Diagnostics",
    diagnosticsTitle: "Copy redacted diagnostics report",
    save: "Save Settings",
  },
};

export function getStrings(lang: string | null | undefined): UiStrings {
  return resolveUiLang(lang) === "en" ? EN : RU;
}
