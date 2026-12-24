# Сторонние компоненты

Проект распространяется под MIT (см. `LICENSE`). Ниже — компоненты, которые
используются при сборке и работе.

## FFmpeg

- **Что:** библиотеки `avutil`, `avcodec`, `avformat`, `swscale`, `swresample`
  версии 8.x:
  - x64 — сборка `win64-lgpl-shared`, проект FFmpeg-Builds
    (<https://github.com/FFmpeg-Builds/FFmpeg-Builds>);
  - x86 — сборка `win32-lgpl-shared`, defisym/FFmpeg-Builds-Win32
    (<https://github.com/defisym/FFmpeg-Builds-Win32>).
- **Лицензия:** LGPL 2.1 или новее. GPL-сборки не используются.
- **Как попадает в поставку:** DLL скачиваются скриптом `scripts/fetch-ffmpeg.ps1`
  (`-Arch x64` или `-Arch x86`) и кладутся рядом с `ffplayer.exe` (и внутрь
  установщика при его сборке). В репозитории бинарников FFmpeg нет.
- **Требования LGPL:** библиотеки поставляются отдельными DLL и подключаются
  динамически (`libloading`), исходники FFmpeg доступны на ffmpeg.org; при
  распространении сборки приложите текст LGPL и ссылку на исходники.
- **ABI:** проект закреплён за FFmpeg 8.1 — смещения структур сняты с её
  заголовков отдельно для x64 и x86 (тест `ffi::layout_tests`), мажорные версии
  проверяются при запуске.

## Rust-зависимости (плеер)

| Крейт | Назначение | Лицензия |
| --- | --- | --- |
| `winit` | окно, события, мониторы, полный экран | Apache-2.0 |
| `softbuffer` | вывод кадра в окно | MIT OR Apache-2.0 |
| `tray-icon` (+ `muda`) | иконка и меню трея | MIT OR Apache-2.0 |
| `cpal` | аудиовыход | Apache-2.0 |
| `libloading` | динамическая загрузка FFmpeg | ISC |
| `png` | декодирование иконки трея | MIT OR Apache-2.0 |
| `serde`, `serde_json` | конфиг | MIT OR Apache-2.0 |
| `winreg` | реестр Windows | MIT |
| `dirs` | пути `%APPDATA%` / `%LOCALAPPDATA%` | MIT OR Apache-2.0 |
| `rfd` | диалог выбора файлов | MIT |
| `windows-sys` | Win32 API | MIT OR Apache-2.0 |

## Rust-зависимости (установщик)

| Крейт | Назначение | Лицензия |
| --- | --- | --- |
| `native-windows-gui` | окно установщика на Win32 | MIT |
| `zip` | распаковка встроенного набора | MIT |
| `winreg` | запись в «Приложения и возможности» | MIT |
| `dirs` | пути установки и ярлыков | MIT OR Apache-2.0 |
| `rfd` | выбор папки установки | MIT |
| `windows` | COM-ярлыки, MessageBox | MIT OR Apache-2.0 |

Транзитивные зависимости распространяются под MIT, Apache-2.0, BSD, ISC, Zlib
или Unicode-3.0. Полный список с версиями — в `Cargo.lock`; машинно-читаемые
данные о лицензиях: `cargo metadata --format-version 1`.

## Инструменты сборки (не распространяются)

- Rust toolchain и `rustfmt`/`clippy` — MIT OR Apache-2.0.
- Visual Studio Build Tools и Windows SDK (`rc.exe` для иконки и манифеста) —
  лицензия Microsoft; в поставку не входят.
