# Сборка

## Что нужно

| Компонент | Зачем | Где взять |
| --- | --- | --- |
| Windows 10/11 x64 | хост-платформа для сборки | — |
| Rust stable (MSVC) | компилятор | <https://rustup.rs> |
| Visual Studio Build Tools 2022 | линковщик `link.exe` | установщик VS, workload «Desktop development with C++» |
| Windows SDK 10 | `rc.exe` для иконки и манифеста | ставится вместе с Build Tools |
| PowerShell 5.1+ | скрипты сборки | входит в Windows |

Для 32-битной сборки дополнительно нужны цель Rust `i686-pc-windows-msvc`
(`rustup target add i686-pc-windows-msvc`) и x86-компоненты MSVC и Windows SDK
(входят в тот же workload «Desktop development with C++»; проверьте наличие
`Hostx64\x86\link.exe`, `lib\x86` у MSVC и `um\x86` у Windows SDK).

FFmpeg SDK **не нужен**: DLL скачиваются готовыми и подключаются во время
выполнения. `pkg-config`, `bindgen`, `libclang` не требуются.

Проверка окружения:

```powershell
rustc --version          # stable, *-pc-windows-msvc
rustup target list --installed   # нужна i686-pc-windows-msvc для x86
where.exe rc.exe         # или найдётся в Windows Kits автоматически
```

## Быстрая сборка

```powershell
git clone <адрес-репозитория> ffplayer
cd ffplayer

# плеер + пять DLL FFmpeg рядом с exe
powershell -ExecutionPolicy Bypass -File scripts\build.ps1

# готовый установщик x64 dist\FFPlayer-Setup-<версия>.exe
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1

# 32-битные плеер и установщик dist\FFPlayer-Setup-<версия>-x86.exe
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Arch x86
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -Arch x86
```

`build.ps1` вызывает `fetch-ffmpeg.ps1` (скачивает `win64-lgpl-shared` FFmpeg 8.1
с FFmpeg-Builds), затем `cargo build --release` и копирует DLL в
`target\release`. С ключом `-Arch x86` скачивается `win32-lgpl-shared` FFmpeg 8.1
из defisym/FFmpeg-Builds-Win32 в `deps\ffmpeg-x86`, а сборка идёт с
`--target i686-pc-windows-msvc` в `target\i686-pc-windows-msvc\release`.

`build-installer.ps1` собирает набор файлов в `dist\payload` (для x86 —
`dist\payload-x86`), упаковывает его в `dist\payload.zip` (для x86 —
`dist\payload-x86.zip`) и встраивает в установщик. Установщик x86 собирается с
`--target i686-pc-windows-msvc` и берёт набор `payload-x86.zip` (выбор в
`installer\build.rs` по `CARGO_CFG_TARGET_ARCH`).

## Отдельные команды

```powershell
cargo build --release                    # ffplayer.exe (x64) без DLL FFmpeg
cargo build --release --manifest-path installer\Cargo.toml
cargo build --release --target i686-pc-windows-msvc
cargo build --release --target i686-pc-windows-msvc --manifest-path installer\Cargo.toml
```

Если `dist\payload.zip` отсутствует, установщик всё равно собирается — в него
встраивается пустой набор, а при запуске сработает проверка обязательных файлов
и установка остановится с понятным сообщением. Это сделано для CI и для
`cargo clippy` без скачивания FFmpeg.

## Куда кладутся артефакты

```
target\release\ffplayer.exe            плеер x64
target\release\av*-*.dll, sw*.dll      FFmpeg x64 (рядом с exe)
dist\payload.zip                       набор для установщика x64
dist\FFPlayer-Setup-<версия>.exe       установщик x64
deps\ffmpeg\                           архив и SDK FFmpeg x64
target\i686-pc-windows-msvc\release\ffplayer.exe   плеер x86
target\i686-pc-windows-msvc\release\*.dll          FFmpeg x86 (рядом с exe)
dist\payload-x86.zip                   набор для установщика x86
dist\FFPlayer-Setup-<версия>-x86.exe   установщик x86
deps\ffmpeg-x86\                       архив и SDK FFmpeg x86
```

`target/`, `dist/`, `deps/` исключены из git (`.gitignore`).

## Статический CRT

В `.cargo/config.toml` включено для обеих архитектур:

```toml
[target.x86_64-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]

[target.i686-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]
```

Поэтому все exe (плеер и установщик, x64 и x86) не требуют `VCRUNTIME140.dll` и
распространяемого пакета Visual C++. Универсальный CRT (`api-ms-win-crt-*`)
нужен самим DLL FFmpeg и входит в Windows 10/11.

## FFmpeg: версия и ABI

Проект закреплён за FFmpeg 8.1:

- ожидаемые мажорные версии — `avcodec 62`, `avformat 62`, `avutil 60`,
  `swscale 9`, `swresample 6` (`src/ffi.rs`);
- смещения полей структур сняты компилятором MSVC (`offsetof`) с заголовков
  8.1 отдельно для x64 (`win64-lgpl-shared`) и x86 (`win32-lgpl-shared`):
  на 32 битах указатели и выравнивание другие, поэтому в `src/ffi.rs` две
  раскладки под `cfg(target_pointer_width)`; тест `ffi::layout_tests` сверяет
  все используемые смещения с этими значениями — при смене версии FFmpeg их
  нужно пересчитать;
- при запуске версии сверяются, при несовпадении плеер пишет ошибку в журнал и
  не открывает файл.

Свои DLL 8.x той же разрядности можно положить рядом с `ffplayer.exe` или в
`deps\ffmpeg\bin` (x64) / `deps\ffmpeg-x86\bin` (x86) — они будут найдены
раньше системных.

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

# то же для 32-битной цели (job «Windows x86»)
cargo clippy --release --target i686-pc-windows-msvc --all-targets -- -D warnings
cargo test --release --target i686-pc-windows-msvc
cargo clippy --release --target i686-pc-windows-msvc --all-targets --manifest-path installer\Cargo.toml -- -D warnings
```

## Типовые проблемы сборки

- `link.exe not found` — не установлены Build Tools или выбрана GNU-цепочка;
  переключитесь на `stable-x86_64-pc-windows-msvc`.
- `link.exe not found` при `--target i686-pc-windows-msvc` — не установлены
  x86-компоненты MSVC / Windows SDK: добавьте в Visual Studio Installer
  компоненты C++ x86 и Windows SDK.
- `rc.exe не найден` — сборка продолжится без иконки/манифеста; для релиза
  установите Windows SDK.
- Долгая первая сборка — нормально: ~250 крейтов, затем инкрементально быстро.
- Антивирус может задерживать запуск свежесобранного exe — это не ошибка кода.
