# Как участвовать в проекте

Спасибо за интерес к FFPlayer. Ниже — минимальный рабочий процесс.

## Требования

- Windows 10/11 x64; для сборки x86 — цель `i686-pc-windows-msvc` и x86-компоненты
  MSVC/Windows SDK.
- Rust stable с MSVC-цепочкой (`rustup default stable-x86_64-pc-windows-msvc`).
- Visual Studio Build Tools с Windows SDK (нужен `rc.exe` для иконки и манифеста).
- PowerShell 5.1+ для скриптов сборки.

FFmpeg SDK не требуется: библиотеки загружаются во время выполнения.

## Сборка и проверки

```powershell
# плеер + DLL FFmpeg
powershell -ExecutionPolicy Bypass -File scripts\build.ps1

# форматирование и линтер (как в CI)
cargo fmt --all -- --check
cargo clippy --release --all-targets -- -D warnings

# тесты
cargo test --release

# установщик
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1

# 32-битная сборка и проверки
rustup target add i686-pc-windows-msvc
cargo test --release --target i686-pc-windows-msvc
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -Arch x86
```

Перед отправкой изменений достаточно прогнать `cargo fmt --all`, `cargo clippy`
и `cargo test`; CI проверяет то же самое для плеера и установщика в вариантах
x64 и x86.

## Стиль кода

- Форматирование — `rustfmt`, без ручных отступов.
- Предупреждения `clippy` считаются ошибками (`-D warnings`).
- Комментарии — по-русски, только там, где объясняют причину решения, а не
  пересказывают код.
- Ошибки возвращаются как `Result<_, String>` с понятным текстом на русском;
  паники в рабочем коде не используем.
- Не увеличивайте публичный API без необходимости: это приложение, а не библиотека.

## Что важно не сломать

- **ABI FFmpeg.** Смещения полей в `src/ffi.rs` сняты с заголовков FFmpeg 8.1
  отдельно для x64 и x86 (тест `ffi::layout_tests`). При смене версии FFmpeg
  нужно пересчитать `offsetof` для обеих архитектур и обновить константы, иначе
  возможны падения в декодере.
- **Единственный экземпляр.** Тесты запускайте с `--selftest` (он не блокируется
  мьютексом) либо закрывайте работающий плеер.
- **Иконка и манифест.** Установщик без манифеста Common Controls v6 падает с
  `0xC0000139`; ресурсы собираются `rc.exe`.
- **Артефакты.** `dist/`, `deps/`, `target/` не коммитятся.

## Pull request

1. Опишите, что меняется и зачем; для исправления — шаги воспроизведения.
2. Укажите, как проверяли (`cargo test`, `--selftest` на файле, ручная проверка).
3. Обновите документацию, если меняется поведение, флаги или структура файлов:
   `README.md`, `docs/USAGE.md`, `docs/BUILD.md`, `CHANGELOG.md`.
4. Один PR — одна логическая правка. Форматирование и переименования — отдельно.

## Документация

- `README.md` — кратко: что это, как собрать и запустить.
- `docs/BUILD.md` — сборка и требования.
- `docs/USAGE.md` — параметры, горячие клавиши, конфиг.
- `docs/ARCHITECTURE.md` — как устроено внутри.
- `docs/TROUBLESHOOTING.md` — типовые проблемы.

## Лицензия

Отправляя изменения, вы соглашаетесь, что они распространяются под MIT
(см. `LICENSE`).
