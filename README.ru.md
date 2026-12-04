<p align="center">
  <a href="https://github.com/perlyer/Voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Логотип Voxi" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">Приватный локальный рекордер созвонов, распознавание речи и рабочая память встреч.</p>

<p align="center">
  <a href="https://github.com/perlyer/Voxi/releases"><strong>Скачать</strong></a> ·
  <a href="#macos">macOS</a> ·
  <a href="#windows">Windows</a> ·
  <a href="#linux">Linux</a> ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/perlyer/Voxi/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/perlyer/Voxi/ci.yml?branch=main&style=flat-square&label=CI&color=2ea44f"></a>
  <a href="https://github.com/perlyer/Voxi/releases"><img alt="Release" src="https://img.shields.io/github/v/release/perlyer/Voxi?style=flat-square&label=Release&color=3b82f6"></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/github/license/perlyer/Voxi?style=flat-square&label=License&color=64748b"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-ff6b00?style=flat-square">
</p>

<p align="center">
  <img src="./.github/readme/hero.png" width="100%" alt="Интерфейс Voxi с цветной волной спикеров, фильтрами и локальной расшифровкой" />
</p>

**Voxi** записывает ваш микрофон и системный звук в две раздельные FLAC-дорожки (`You` / `Other`) и расшифровывает речь **100% локально** через `whisper.cpp` или Сбер **GigaAM v3** (`sherpa-onnx`). Аудио, транскрипты, поиск FTS5, ИИ-разборы и граф разговоров хранятся локально на вашем компьютере без обязательного облака и телеметрии.

## Что внутри (v0.2.0)

- **Нативный захват звука на 3 ОС.** ScreenCaptureKit на macOS, WASAPI loopback на Windows (без виртуальных кабелей) и PipeWire / PulseAudio monitor на Linux с отказоустойчивым append-only FLAC-спулом.
- **Два локальных ASR-движка.** `whisper.cpp` (Apple Metal / NVIDIA CUDA / CPU) для 90+ языков и **GigaAM v3** (`RNN-T` / `CTC` через `sherpa-onnx`) с высоким качеством русской речи и автоматической пунктуацией.
- **Двухдорожечный аудиоплеер.** Синхронное проигрывание `You` / `Other`, бело-оранжевая волна по спикерам, скорость `1×`–`2×`, перемотка по клику и шорткаты (`Space`, `←` / `→`).
- **Спикеры и фильтры.** Цветовое выделение собеседников, переименование спикера по клику с сохранением в Markdown/JSON/FTS5 и быстрый фильтр по участникам.
- **Опциональный ИИ-разбор и встроенный `llama-server`.** Структурированное саммари, кликабельные таймкоды `[MM:SS]`, список задач и пресеты встреч (`Авто`, `Дейли`, `1-на-1`, `Клиент`, `Интервью`). Поддерживаются Ollama, LM Studio, облачные API и встроенный запуск `llama.cpp` со скачиванием GGUF (`Qwen3`, `Gemma 3`).
- **Спроси Voxi и Граф знаний.** Чат по одному созвону или всей базе со ссылками `[MM:SS]`, интерактивный граф сущностей на Canvas, пакетный разбор архива и экспорт заметок в **Obsidian**.
- **Системный трей и глобальный шорткат.** Старт и остановка записи из любого приложения через `⌘⇧R` (`Ctrl+Shift+R`) или иконку в менюбаре.

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/graph.png" width="100%" alt="Интерактивный граф знаний со связями созвонов, проектов и людей" />
      <p align="center"><sub><strong>Граф знаний и пакетный ИИ</strong> — связи между встречами и массовый разбор архива</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Настройки Voxi: Whisper, GigaAM v3, встроенный llama.cpp и провайдеры ИИ" />
      <p align="center"><sub><strong>Модели и ИИ</strong> — Whisper, GigaAM v3, Ollama, LM Studio или встроенный llama.cpp</sub></p>
    </td>
  </tr>
</table>

## Установка

Скачайте сборку для вашей ОС в разделе [Releases](https://github.com/perlyer/Voxi/releases):

| ОС | Пакет | Движки распознавания |
|---|---|---|
| **macOS** (Apple Silicon) | `.dmg` | `brew install whisper-cpp` (Metal) + встроенная загрузка `sherpa-onnx` |
| **Windows** (x64) | `.exe` / `.msi` | Загрузка в 1 клик в Настройках (`whisper.cpp` CPU/CUDA + `sherpa-onnx`) |
| **Linux** (x64) | `.AppImage` | `whisper-server` в `PATH` + встроенная загрузка `sherpa-onnx` |

<a name="macos"></a>
### macOS (Apple Silicon)
1. Установите `whisper.cpp` с поддержкой Metal (опционально, если используете GigaAM v3):
   ```bash
   brew install whisper-cpp
   ```
   *(Для встроенного запуска локальных LLM можно также поставить `brew install llama.cpp`.)*
2. Откройте `.dmg`, перенесите **Voxi.app** в «Программы». При первом запуске (сборка с ad-hoc подписью без платного Apple Developer ID) нажмите **Системные настройки → Конфиденциальность и безопасность → Открыть в любом случае** или выполните:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
3. Выдайте доступ к **Микрофону** и **Записи экрана и системного звука**, затем скачайте модель Whisper или GigaAM в **Настройках**.

<a name="windows"></a>
### Windows
1. Запустите установщик из [Releases](https://github.com/perlyer/Voxi/releases) (при появлении SmartScreen нажмите **Подробнее → Выполнить в любом случае**).
2. Откройте **Настройки** в Voxi, скачайте движок `whisper.cpp` (**CPU** или **NVIDIA CUDA**) либо `sherpa-onnx` и выберите модель.
   *(Требуются [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) и процессор с AVX.)*

<a name="linux"></a>
### Linux
1. Установите `whisper-server` из `whisper.cpp` в `PATH` (или загрузите `sherpa-onnx` прямо в Настройках).
2. Запустите `.AppImage` из [Releases](https://github.com/perlyer/Voxi/releases).

## Модели распознавания

| Модель | Движок | Размер | Для чего подходит |
|---|---|---|---|
| **Base** | `whisper.cpp` | 148 МБ | Быстрая работа на любом CPU |
| **Small** | `whisper.cpp` | 488 МБ | Баланс скорости и точности |
| **Large v3 Turbo** | `whisper.cpp` | 574 МБ | Быстрая мультиязычная (Metal / CUDA) |
| **Podlodka Turbo RU** | `whisper.cpp` | 1,620 МБ | Русский файн-тюн Large v3 Turbo |
| **Large v3** | `whisper.cpp` | 3,095 МБ | Максимальный запас качества |
| **GigaAM v3 E2E RNN-T** | `sherpa-onnx` | ~225 МБ | Лучшее распознавание RU + пунктуация |
| **GigaAM v3 E2E CTC** | `sherpa-onnx` | ~220 МБ | Быстрая RU-модель с пунктуацией на CPU |

Все загружаемые модели и движки распознавания проверяются по эталонным **SHA-256** хешам.

## Разработка

```bash
npm --prefix apps/desktop ci
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop test -- --run
npm --prefix apps/desktop run build

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

npm --prefix apps/desktop run tauri dev
```

## Лицензия

Исходный код распространяется по лицензии [MIT](./LICENSE).
