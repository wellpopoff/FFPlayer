# Сборка

## Что нужно

| Компонент | Зачем | Где взять |
| --- | --- | --- |
| Windows 10/11 x64 | целевая платформа | — |
| Rust stable (MSVC) | компилятор | <https://rustup.rs> |
| Visual Studio Build Tools 2022 | линковщик `link.exe` | установщик VS, workload «Desktop development with C++» |
| Windows SDK 10 | `rc.exe` для иконки и манифеста | ставится вместе с Build Tools |
| PowerShell 5.1+ | скрипты сборки | входит в Windows |

FFmpeg SDK **не нужен**: DLL скачиваются готовыми и подключаются во время
выполнения. `pkg-config`, `bindgen`, `libclang` не требуются.

Проверка окружения:

```powershell
rustc --version          # stable, *-pc-windows-msvc
where.exe rc.exe         # или найдётся в Windows Kits автоматически
```

## Быстрая сборка

```powershell
git clone <адрес-репозитория> ffplayer
cd ffplayer

# плеер + пять DLL FFmpeg рядом с exe
powershell -ExecutionPolicy Bypass -File scripts\build.ps1

# готовый установщик dist\FFPlayer-Setup-<версия>.exe
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

`build.ps1` вызывает `fetch-ffmpeg.ps1` (скачивает `win64-lgpl-shared` FFmpeg 8.1
с FFmpeg-Builds), затем `cargo build --release` и копирует DLL в
`target\release`.

`build-installer.ps1` собирает набор файлов в `dist\payload`, упаковывает его в
`dist\payload.zip` и встраивает в установщик.

## Отдельные команды

```powershell
cargo build --release                    # ffplayer.exe без DLL FFmpeg
cargo build --release --manifest-path installer\Cargo.toml
```

Если `dist\payload.zip` отсутствует, установщик всё равно собирается — в него
встраивается пустой набор, а при запуске сработает проверка обязательных файлов
и установка остановится с понятным сообщением. Это сделано для CI и для
`cargo clippy` без скачивания FFmpeg.

## Куда кладутся артефакты

```
target\release\ffplayer.exe            плеер
target\release\av*-*.dll, sw*.dll      FFmpeg (рядом с exe)
dist\payload.zip                       набор для установщика
dist\FFPlayer-Setup-<версия>.exe       установщик
deps\ffmpeg\                           скачанный архив и распакованный SDK
```

`target/`, `dist/`, `deps/` исключены из git (`.gitignore`).

## Статический CRT

В `.cargo/config.toml` включено:

```toml
[target.x86_64-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]
```

Поэтому оба exe не требуют `VCRUNTIME140.dll` и распространяемого пакета
Visual C++. Универсальный CRT (`api-ms-win-crt-*`) нужен самим DLL FFmpeg и
входит в Windows 10/11.

## FFmpeg: версия и ABI

Проект закреплён за FFmpeg 8.1:

- ожидаемые мажорные версии — `avcodec 62`, `avformat 62`, `avutil 60`,
  `swscale 9`, `swresample 6` (`src/ffi.rs`);
- смещения полей структур сняты компилятором MSVC (`offsetof`) с заголовков
  8.1 — при смене версии FFmpeg их нужно пересчитать;
- при запуске версии сверяются, при несовпадении плеер пишет ошибку в журнал и
  не открывает файл.

Свои DLL 8.x можно положить рядом с `ffplayer.exe` или в `deps\ffmpeg\bin` —
они будут найдены раньше системных.

## Иконка

`assets/ffplayer.ico` (16–256 px) встроена в оба exe через `app.rc` + `build.rs`.
Перерисовать и пересобрать:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\make-icon.ps1
```

Скрипт создаёт `assets/ffplayer.ico`, `ffplayer-256.png`, а также 32/48 px PNG
для трея и иконки окна.

## Проверки как в CI

```powershell
cargo fmt --all -- --check
cargo clippy --release --all-targets -- -D warnings
cargo test --release

cargo fmt --all --manifest-path installer\Cargo.toml -- --check
cargo clippy --release --all-targets --manifest-path installer\Cargo.toml -- -D warnings
```

## Типовые проблемы сборки

- `link.exe not found` — не установлены Build Tools или выбрана GNU-цепочка;
  переключитесь на `stable-x86_64-pc-windows-msvc`.
- `rc.exe не найден` — сборка продолжится без иконки/манифеста; для релиза
  установите Windows SDK.
- Долгая первая сборка — нормально: ~250 крейтов, затем инкрементально быстро.
- Антивирус может задерживать запуск свежесобранного exe — это не ошибка кода.
