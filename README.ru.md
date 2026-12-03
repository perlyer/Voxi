<p align="center">
  <a href="https://github.com/perlyer/Voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Логотип Voxi" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">Приватный локальный рекордер созвонов и распознавание речи.</p>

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
  <img src="./.github/readme/hero.png" width="100%" alt="Интерфейс Voxi с расшифровкой двухдорожечного созвона на локальном Apple Metal" />
</p>

**Voxi** записывает ваш микрофон и системный звук в две раздельные FLAC-дорожки без потери качества и расшифровывает речь **100% локально** через `whisper.cpp`. Никаких облачных API, Python, аккаунтов и телеметрии.

## Что внутри

- **Нативный захват звука на 3 ОС.** ScreenCaptureKit на macOS, нативный WASAPI loopback на Windows (без виртуальных кабелей), PipeWire / PulseAudio monitor на Linux.
- **Автоматическое разделение спикеров (`You` / `Other`).** Две независимые аудиодорожки сразу разделяют ваш голос и собеседника без тяжёлой диаризации.
- **Режимы Live и После звонка.** Переключайте в настройках: потоковое распознавание прямо во время созвона (текст готов за ~1–2 с после Стоп) или постобработка после звонка.
- **Быстрый `whisper.cpp` + VAD.** Энергетический VAD вырезает тишину ещё до отправки в модель — это ускоряет работу в 2–3× и убирает галлюцинации на тишине.
- **Модели с проверкой SHA-256.** Загрузка `Base`, `Small` и `Large v3 Turbo` (а на Windows — и самого движка CPU/CUDA) в один клик прямо из настроек.
- **Чистый текст и экспорт.** Фильтр `[музыка]`/штампов субтитров, словарь терминов с Левенштейном, быстрый поиск по диалогу и экспорт в Markdown/JSON.
- **Надёжный spool.** Append-only FLAC-запись гарантирует сохранность аудио даже при аварийном закрытии приложения.

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/recording.png" width="100%" alt="Во время записи: индикаторы микрофона, системного звука и Live Whisper" />
      <p align="center"><sub><strong>Live-запись и стриминг</strong> — раздельные индикаторы дорожек и текст в реальном времени</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Окно настроек локального Whisper" />
      <p align="center"><sub><strong>Локальные модели и настройки</strong> — загрузка с SHA-256, Metal/CUDA/CPU, словарь терминов</sub></p>
    </td>
  </tr>
</table>

## Установка

Скачайте сборку для вашей ОС в разделе [Releases](https://github.com/perlyer/Voxi/releases):

| ОС | Пакет | Движок распознавания |
|---|---|---|
| **macOS** (Apple Silicon) | `.dmg` | `brew install whisper-cpp` (Apple Metal GPU) |
| **Windows** (x64) | `.exe` / `.msi` | Загрузка в 1 клик в Настройках (CPU или NVIDIA CUDA) |
| **Linux** (x64) | `.AppImage` | `whisper-server` из `whisper.cpp` в `PATH` |

<a name="macos"></a>
### macOS (Apple Silicon)
1. Установите `whisper.cpp` с поддержкой Metal:
   ```bash
   brew install whisper-cpp
   ```
2. Откройте `.dmg`, перенесите **Voxi.app** в «Программы». При первом запуске (сборка без платного Apple Developer ID) нажмите **Системные настройки → Конфиденциальность и безопасность → Открыть в любом случае** или выполните:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
3. Выдайте доступ к **Микрофону** и **Записи экрана и системного звука**, затем скачайте модель в **Настройках**.

<a name="windows"></a>
### Windows
1. Запустите установщик из [Releases](https://github.com/perlyer/Voxi/releases) (при появлении SmartScreen нажмите **Подробнее → Выполнить в любом случае**).
2. Откройте **Настройки** в Voxi, скачайте движок **CPU** (9 МБ) или **NVIDIA CUDA** (685 МБ) и выберите модель.
   *(Требуются [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) и процессор с AVX.)*

<a name="linux"></a>
### Linux
1. Установите `whisper-server` из `whisper.cpp` в `PATH` (или укажите путь в **Настройках**).
2. Запустите `.AppImage` из [Releases](https://github.com/perlyer/Voxi/releases).

## Модели Whisper

| Модель | Файл | Размер | Для чего подходит |
|---|---|---|---|
| **Base** | `ggml-base.bin` | 148 МБ | Мгновенная работа на любом CPU |
| **Small** | `ggml-small.bin` | 488 МБ | Повышенная точность на CPU / GPU |
| **Large v3 Turbo** | `ggml-large-v3-turbo-q5_0.bin` | 574 МБ | Максимальное качество (Apple Metal / NVIDIA CUDA) |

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
