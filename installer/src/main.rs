//! Графический установщик FFPlayer.
//!
//! Один exe: внутри zip с плеером и библиотеками FFmpeg. Ставит программу в
//! профиль пользователя (без запроса прав администратора) или для всех
//! пользователей в Program Files (с запросом прав администратора), создаёт
//! ярлыки, регистрирует ассоциации видеофайлов, пишет запись в «Приложения и
//! возможности» и кладёт рядом «Справка.txt».
//!
//!   ffplayer-setup.exe                             графическая установка
//!   ffplayer-setup.exe /S                          тихая установка для текущего пользователя
//!   ffplayer-setup.exe /S /allusers                тихая установка для всех в Program Files
//!   ffplayer-setup.exe /D=C:\FFPlayer              установка в указанную папку
//!   ffplayer-setup.exe /allusers /D=D:\FFPlayer    для всех пользователей в свою папку
//!   uninstall.exe /uninstall                       удаление (тот же файл в папке программы)
//!   uninstall.exe /uninstall /S                    тихое удаление

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use native_windows_gui as nwg;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS};
use winreg::RegKey;

const APP_NAME: &str = "FFPlayer";
const APP_TITLE: &str = "FFPlayer — видеоплеер";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const ARCH_TAG: &str = if cfg!(target_arch = "x86") {
    " (x86)"
} else {
    ""
};
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\FFPlayer";
const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));

/// Всё, что плееру нужно для запуска: он сам и пять библиотек FFmpeg.
/// Установщик проверяет этот список после распаковки, чтобы битый или
/// неполный набор не превращался в «плеер не запускается» у пользователя.
const REQUIRED_FILES: &[&str] = &[
    "ffplayer.exe",
    "avutil-60.dll",
    "avcodec-62.dll",
    "avformat-62.dll",
    "swscale-9.dll",
    "swresample-6.dll",
];

const PLAYER_HELP: &str = "\
FFPlayer — полноэкранный видеоплеер (Rust + FFmpeg 8.1, LGPL)

ВОЗМОЖНОСТИ
• Полноэкранное воспроизведение контейнеров MP4, MKV, WebM, AVI, MOV, TS, M2TS, FLV, WMV и других.
• Декодирование силами FFmpeg: H.264, HEVC, VP9, AV1, MPEG-4, FFV1, а также AAC, MP3, Opus, Vorbis, FLAC.
• Звук через системное устройство, картинка синхронизируется по проигранным аудиокадрам.
• Иконка в трее: открыть файл, пауза, следующий/предыдущий, повтор, свернуть, выход.
• Режимы повтора: выключен, один файл (по умолчанию), весь список; лимит — бесконечно, 1, 2, 3, 5, 10 раз.
• Выбор монитора для полноэкранного режима: трей → «Экран» или параметр --monitor N.
• Плейлист: файлы из командной строки, перетаскивание в окно, диалог открытия из трея.
• Экран не засыпает во время воспроизведения, курсор скрывается в полном экране.

ГОРЯЧИЕ КЛАВИШИ
Space            пауза / продолжить
F, F11           полный экран и обратно
Esc              выйти из полного экрана (в окне — свернуть в трей)
← / →            перемотка на 5 секунд (с Shift — на 60 секунд)
↑ / ↓            громкость
Home / End       начало / конец файла
R                переключить режим повтора
N / P            следующий / предыдущий файл
H                свернуть в трей
Ctrl+Q           выход
колесо мыши      громкость
клик в полном экране   пауза

КОМАНДНАЯ СТРОКА
ffplayer.exe film.mkv
ffplayer.exe --repeat all --limit 0 film.mkv
ffplayer.exe --repeat one --limit 3 --volume 80 film.mp4
ffplayer.exe --monitor 2 --fullscreen film.mkv
ffplayer.exe --fullscreen --filter bicubic film.mkv
ffplayer.exe --selftest film.mkv      проверка декодирования без окна
ffplayer.exe --register               зарегистрировать ассоциации файлов
ffplayer.exe --unregister             снять ассоциации

ГДЕ ЧТО ЛЕЖИТ
Программа:  %LOCALAPPDATA%\\Programs\\FFPlayer — для текущего пользователя,
            либо %ProgramFiles%\\FFPlayer — для всех пользователей.
Настройки:  %APPDATA%\\FFPlayer\\config.json
Журнал:     %LOCALAPPDATA%\\FFPlayer\\ffplayer.log
Справка:    Справка.txt в папке программы.
Удаление:   «Параметры → Приложения → Установленные приложения» → FFPlayer,
            либо uninstall.exe /uninstall в папке программы.

ВАЖНО
• Плееру нужны DLL FFmpeg 8.x — установщик уже кладёт их рядом с ffplayer.exe.
• Видео декодируется программно; аппаратное ускорение пока не используется.
• Для установки в Program Files (для всех пользователей) нужны права администратора:
  ассоциации тогда пишутся в HKLM\\Software\\Classes. При установке для текущего
  пользователя ассоциации пишутся в HKCU\\Software\\Classes, права не нужны.
";

struct Args {
    silent: bool,
    uninstall: bool,
    dir: Option<PathBuf>,
    desktop: bool,
    start_menu: bool,
    associations: bool,
    all_users: bool,
    elevated: bool,
    help: bool,
}

impl Args {
    fn parse() -> Args {
        let mut args = Args {
            silent: false,
            uninstall: false,
            dir: None,
            desktop: true,
            start_menu: true,
            associations: true,
            all_users: false,
            elevated: false,
            help: false,
        };
        for arg in std::env::args().skip(1) {
            let lower = arg.to_lowercase();
            if lower == "/s" || lower == "-s" || lower == "--silent" {
                args.silent = true;
            } else if lower == "/uninstall" || lower == "--uninstall" || lower == "-u" {
                args.uninstall = true;
            } else if lower == "--help" || lower == "/?" || lower == "-h" {
                args.help = true;
            } else if lower == "--no-desktop" {
                args.desktop = false;
            } else if lower == "--no-start-menu" {
                args.start_menu = false;
            } else if lower == "--no-assoc" || lower == "--no-associations" {
                args.associations = false;
            } else if lower == "/all"
                || lower == "/allusers"
                || lower == "--all-users"
                || lower == "/all-users"
            {
                args.all_users = true;
            } else if lower == "--elevated" {
                args.elevated = true;
            } else if let Some(rest) = arg
                .strip_prefix("/D=")
                .or_else(|| arg.strip_prefix("/d="))
                .or_else(|| arg.strip_prefix("--dir="))
            {
                args.dir = Some(PathBuf::from(rest.trim_matches('"')));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            let name = exe
                .file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if name.starts_with("uninstall") {
                args.uninstall = true;
            }
        }
        args
    }
}

struct InstallOpts {
    dir: PathBuf,
    desktop: bool,
    start_menu: bool,
    associations: bool,
    all_users: bool,
}

fn main() {
    let args = Args::parse();
    log_line(&format!(
        "старт: silent={} uninstall={} all_users={} dir={:?}",
        args.silent, args.uninstall, args.all_users, args.dir
    ));

    if args.help {
        message_box(PLAYER_HELP, APP_TITLE, MB_OK | MB_ICONINFORMATION);
        return;
    }
    if args.uninstall {
        run_uninstall(&args);
        return;
    }
    if args.silent {
        let opts = InstallOpts {
            dir: args
                .dir
                .clone()
                .unwrap_or_else(|| default_dir(args.all_users)),
            desktop: args.desktop,
            start_menu: args.start_menu,
            associations: args.associations,
            all_users: args.all_users,
        };
        match do_install(&opts, &mut |_| {}) {
            Ok(()) => {
                log_line("тихая установка завершена");
                if args.elevated {
                    message_box(
                        "FFPlayer установлен.\n\nЗапустить можно из меню «Пуск» или с рабочего стола.\nПо умолчанию включён повтор одного файла (клавиша R меняет режим).\nСправка: «Справка.txt» в папке программы.",
                        APP_TITLE,
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
            Err(e) => {
                log_line(&format!("ошибка тихой установки: {e}"));
                if args.elevated {
                    message_box(&e, APP_TITLE, MB_OK | MB_ICONERROR);
                }
                std::process::exit(1);
            }
        }
        return;
    }

    run_gui(args);
}

// ---------------------------------------------------------------------------
// Графический интерфейс
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum UiState {
    Idle,
    Progress(String),
    Done(Result<(), String>),
}

fn run_gui(args: Args) {
    if nwg::init().is_err() {
        log_line("nwg::init не удался, перехожу в тихий режим");
        let opts = InstallOpts {
            dir: args
                .dir
                .clone()
                .unwrap_or_else(|| default_dir(args.all_users)),
            desktop: args.desktop,
            start_menu: args.start_menu,
            associations: args.associations,
            all_users: args.all_users,
        };
        let _ = do_install(&opts, &mut |_| {});
        return;
    }
    let _ = nwg::Font::set_global_family("Segoe UI");

    let initial_dir = args
        .dir
        .clone()
        .unwrap_or_else(|| default_dir(args.all_users));
    let window_title = format!("FFPlayer {APP_VERSION}{ARCH_TAG} — установка");

    let mut window = nwg::Window::default();
    nwg::Window::builder()
        .size((780, 640))
        .position((280, 120))
        .title(&window_title)
        .build(&mut window)
        .unwrap();

    let mut font_big = nwg::Font::default();
    let _ = nwg::Font::builder()
        .family("Segoe UI")
        .size(22)
        .weight(700)
        .build(&mut font_big);
    let mut font_ui = nwg::Font::default();
    let _ = nwg::Font::builder()
        .family("Segoe UI")
        .size(16)
        .build(&mut font_ui);

    let mut label_title = nwg::Label::default();
    let _ = nwg::Label::builder()
        .text("FFPlayer")
        .position((24, 16))
        .size((400, 34))
        .font(Some(&font_big))
        .parent(&window)
        .build(&mut label_title);

    let mut label_desc = nwg::Label::default();
    let _ = nwg::Label::builder()
        .text("Полноэкранный видеоплеер для Windows 10/11 · Rust + FFmpeg 8.1 (LGPL)")
        .position((24, 52))
        .size((730, 22))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut label_desc);

    let mut label_dir = nwg::Label::default();
    let _ = nwg::Label::builder()
        .text("Папка установки:")
        .position((24, 90))
        .size((120, 22))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut label_dir);

    let mut input_dir = nwg::TextInput::default();
    let _ = nwg::TextInput::builder()
        .text(&initial_dir.to_string_lossy())
        .position((150, 88))
        .size((450, 26))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut input_dir);

    let mut btn_browse = nwg::Button::default();
    let _ = nwg::Button::builder()
        .text("Обзор…")
        .position((612, 86))
        .size((136, 30))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut btn_browse);

    let mut check_allusers = nwg::CheckBox::default();
    let _ = nwg::CheckBox::builder()
        .text("Для всех пользователей (Program Files)")
        .position((28, 124))
        .size((420, 24))
        .check_state(if args.all_users {
            nwg::CheckBoxState::Checked
        } else {
            nwg::CheckBoxState::Unchecked
        })
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut check_allusers);

    let mut check_desktop = nwg::CheckBox::default();
    let _ = nwg::CheckBox::builder()
        .text("Ярлык на рабочем столе")
        .position((28, 152))
        .size((300, 24))
        .check_state(nwg::CheckBoxState::Checked)
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut check_desktop);

    let mut check_start = nwg::CheckBox::default();
    let _ = nwg::CheckBox::builder()
        .text("Ярлыки в меню «Пуск»")
        .position((28, 180))
        .size((300, 24))
        .check_state(nwg::CheckBoxState::Checked)
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut check_start);

    let mut check_assoc = nwg::CheckBox::default();
    let _ = nwg::CheckBox::builder()
        .text("Связать видеофайлы с FFPlayer")
        .position((28, 208))
        .size((340, 24))
        .check_state(nwg::CheckBoxState::Checked)
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut check_assoc);

    let mut label_help = nwg::Label::default();
    let _ = nwg::Label::builder()
        .text("Справка по плееру")
        .position((24, 242))
        .size((300, 22))
        .font(Some(&font_big))
        .parent(&window)
        .build(&mut label_help);

    // Многострочный edit в Win32 требует \r\n, иначе текст схлопывается в первую строку.
    let help_text = PLAYER_HELP.replace('\n', "\r\n");
    let mut text_help = nwg::TextBox::default();
    let _ = nwg::TextBox::builder()
        .text(&help_text)
        .position((24, 270))
        .size((730, 268))
        .readonly(true)
        .flags(
            nwg::TextBoxFlags::VISIBLE
                | nwg::TextBoxFlags::TAB_STOP
                | nwg::TextBoxFlags::VSCROLL
                | nwg::TextBoxFlags::AUTOVSCROLL,
        )
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut text_help);

    let mut label_status = nwg::Label::default();
    let _ = nwg::Label::builder()
        .text("Готово к установке.")
        .position((24, 560))
        .size((380, 22))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut label_status);

    let mut btn_install = nwg::Button::default();
    let _ = nwg::Button::builder()
        .text("Установить")
        .position((560, 552))
        .size((188, 36))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut btn_install);

    let mut btn_cancel = nwg::Button::default();
    let _ = nwg::Button::builder()
        .text("Отмена")
        .position((408, 552))
        .size((136, 36))
        .font(Some(&font_ui))
        .parent(&window)
        .build(&mut btn_cancel);

    let mut notice = nwg::Notice::default();
    let _ = nwg::Notice::builder().parent(&window).build(&mut notice);

    // Шрифты остаются в области видимости до конца цикла сообщений; явно
    // забывать их не нужно — Drop у Font нет.

    let state: Arc<Mutex<UiState>> = Arc::new(Mutex::new(UiState::Idle));
    let installing = Arc::new(AtomicBool::new(false));

    nwg::bind_event_handler(
        &window.handle,
        &window.handle,
        move |event, _event_data, handle| match event {
            nwg::Event::OnButtonClick => {
                if handle == check_allusers.handle {
                    let all_users = check_allusers.check_state() == nwg::CheckBoxState::Checked;
                    input_dir.set_text(&default_dir(all_users).to_string_lossy());
                } else if handle == btn_browse.handle {
                    let mut dialog = rfd::FileDialog::new().set_title("Папка установки");
                    if !input_dir.text().is_empty() {
                        dialog = dialog.set_directory(input_dir.text());
                    }
                    if let Some(folder) = dialog.pick_folder() {
                        input_dir.set_text(&folder.to_string_lossy());
                    }
                } else if handle == btn_install.handle {
                    let all_users = check_allusers.check_state() == nwg::CheckBoxState::Checked;
                    let mut dir = PathBuf::from(input_dir.text());
                    if dir.as_os_str().is_empty() {
                        label_status.set_text("Укажите папку установки.");
                        return;
                    }
                    // Если отмечено «для всех пользователей», а путь остался
                    // пользовательским по умолчанию — переносим его в Program Files.
                    if all_users && dir == default_dir(false) {
                        dir = default_dir(true);
                        input_dir.set_text(&dir.to_string_lossy());
                    }
                    let opts = InstallOpts {
                        dir,
                        desktop: check_desktop.check_state() == nwg::CheckBoxState::Checked,
                        start_menu: check_start.check_state() == nwg::CheckBoxState::Checked,
                        associations: check_assoc.check_state() == nwg::CheckBoxState::Checked,
                        all_users,
                    };
                    if opts.all_users && !is_admin() {
                        label_status.set_text("Запрос прав администратора…");
                        match run_elevated_install(&opts) {
                            Ok(()) => {
                                label_status
                                    .set_text("Установка выполняется с правами администратора…");
                                nwg::stop_thread_dispatch();
                            }
                            Err(e) => {
                                label_status.set_text("Не удалось получить права администратора.");
                                message_box(&e, APP_TITLE, MB_OK | MB_ICONERROR);
                            }
                        }
                        return;
                    }
                    btn_install.set_enabled(false);
                    btn_cancel.set_enabled(false);
                    btn_browse.set_enabled(false);
                    input_dir.set_enabled(false);
                    check_allusers.set_enabled(false);
                    check_desktop.set_enabled(false);
                    check_start.set_enabled(false);
                    check_assoc.set_enabled(false);
                    label_status.set_text("Установка…");
                    installing.store(true, Ordering::Relaxed);

                    let state = state.clone();
                    let sender = notice.sender();
                    std::thread::spawn(move || {
                        let res = do_install(&opts, &mut |msg: &str| {
                            *state.lock().unwrap() = UiState::Progress(msg.to_string());
                            sender.notice();
                        });
                        *state.lock().unwrap() = UiState::Done(res);
                        sender.notice();
                    });
                } else if handle == btn_cancel.handle {
                    nwg::stop_thread_dispatch();
                }
            }
            nwg::Event::OnNotice => {
                let snapshot = state.lock().unwrap().clone();
                match snapshot {
                    UiState::Progress(msg) => label_status.set_text(&msg),
                    UiState::Done(Ok(())) => {
                        installing.store(false, Ordering::Relaxed);
                        label_status.set_text("Установка завершена.");
                        message_box(
                            "FFPlayer установлен.\n\nЗапустить можно из меню «Пуск» или с рабочего стола.\nПо умолчанию включён повтор одного файла (клавиша R меняет режим).\nСправка: «Справка.txt» в папке программы.",
                            APP_TITLE,
                            MB_OK | MB_ICONINFORMATION,
                        );
                        nwg::stop_thread_dispatch();
                    }
                    UiState::Done(Err(e)) => {
                        installing.store(false, Ordering::Relaxed);
                        label_status.set_text("Ошибка установки — подробности в окне сообщения.");
                        message_box(&e, APP_TITLE, MB_OK | MB_ICONERROR);
                        btn_install.set_enabled(true);
                        btn_cancel.set_enabled(true);
                        btn_browse.set_enabled(true);
                        input_dir.set_enabled(true);
                        check_allusers.set_enabled(true);
                        check_desktop.set_enabled(true);
                        check_start.set_enabled(true);
                        check_assoc.set_enabled(true);
                    }
                    UiState::Idle => {}
                }
            }
            nwg::Event::OnWindowClose => {
                // Закрытие окна во время установки оставило бы недописанные файлы
                // и незарегистрированные ассоциации.
                if installing.load(Ordering::Relaxed) {
                    message_box(
                        "Идёт установка — дождитесь её завершения.",
                        APP_TITLE,
                        MB_OK | MB_ICONINFORMATION,
                    );
                } else {
                    nwg::stop_thread_dispatch();
                }
            }
            _ => {}
        },
    );

    nwg::dispatch_thread_events();
}

// ---------------------------------------------------------------------------
// Установка и удаление
// ---------------------------------------------------------------------------

fn default_dir(all_users: bool) -> PathBuf {
    if all_users {
        program_files_dir().join(APP_NAME)
    } else {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Programs")
            .join(APP_NAME)
    }
}

fn program_files_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

fn desktop_dir(all_users: bool) -> Option<PathBuf> {
    if all_users {
        std::env::var_os("PUBLIC")
            .map(PathBuf::from)
            .map(|p| p.join("Desktop"))
    } else {
        dirs::desktop_dir()
    }
}

fn do_install(opts: &InstallOpts, progress: &mut dyn FnMut(&str)) -> Result<(), String> {
    progress("Распаковка файлов…");
    fs::create_dir_all(&opts.dir).map_err(|e| {
        let admin_hint = if opts.all_users {
            " (для установки в Program Files нужны права администратора)"
        } else {
            ""
        };
        format!("не удалось создать {}: {e}{admin_hint}", opts.dir.display())
    })?;
    let count = extract(&opts.dir)?;
    log_line(&format!(
        "распаковано файлов: {count} в {}",
        opts.dir.display()
    ));

    // Проверяем, что распаковалось всё, без чего плеер не запустится.
    let missing: Vec<&str> = REQUIRED_FILES
        .iter()
        .copied()
        .filter(|name| match fs::metadata(opts.dir.join(name)) {
            Ok(meta) => !meta.is_file() || meta.len() == 0,
            Err(_) => true,
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "В наборе установщика нет обязательных файлов: {}. \
             Пересоберите установщик скриптом scripts\\build-installer.ps1.",
            missing.join(", ")
        ));
    }

    if let Err(e) = fs::write(opts.dir.join("Справка.txt"), PLAYER_HELP) {
        log_line(&format!("не удалось записать справку: {e}"));
    }

    progress("Копирование деинсталлятора…");
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let uninstall_exe = opts.dir.join("uninstall.exe");
    if self_exe.to_string_lossy().to_lowercase() != uninstall_exe.to_string_lossy().to_lowercase() {
        fs::copy(&self_exe, &uninstall_exe)
            .map_err(|e| format!("не удалось записать uninstall.exe: {e}"))?;
    }

    let target = opts.dir.join("ffplayer.exe");
    if !target.exists() {
        return Err("в наборе нет ffplayer.exe".into());
    }

    progress("Создание ярлыков…");
    if opts.start_menu {
        create_shortcut(
            &start_menu_dir(opts.all_users).join("FFPlayer.lnk"),
            &target,
            &opts.dir,
        )?;
    }
    if opts.desktop {
        if let Some(desktop) = desktop_dir(opts.all_users) {
            create_shortcut(&desktop.join("FFPlayer.lnk"), &target, &opts.dir)?;
        }
    }

    progress("Запись в «Приложения и возможности»…");
    write_uninstall_entry(&opts.dir, &uninstall_exe, opts.all_users)?;

    if opts.associations {
        progress("Регистрация ассоциаций видеофайлов…");
        let flag = if opts.all_users {
            "--register-all"
        } else {
            "--register"
        };
        match Command::new(&target).arg(flag).status() {
            Ok(status) if status.success() => log_line("ассоциации зарегистрированы"),
            _ => log_line("ассоциации не зарегистрированы"),
        }
    }

    progress("Готово.");
    Ok(())
}

fn run_uninstall(args: &Args) {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            log_line(&format!("не удалось определить путь: {e}"));
            return;
        }
    };
    let dir = match exe.parent() {
        Some(p) => p.to_path_buf(),
        None => {
            log_line("не удалось определить папку программы");
            return;
        }
    };

    let machine_install = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(UNINSTALL_KEY)
        .is_ok();
    if machine_install && !is_admin() && !args.elevated {
        // Установка для всех пользователей: без прав администратора не удалить
        // ни файлы из Program Files, ни запись реестра — перезапускаемся с UAC.
        if !args.silent {
            let answer = message_box(
                &format!(
                    "Удалить FFPlayer из\n{}\n\nПотребуются права администратора.\nНастройки в %APPDATA%\\FFPlayer будут сохранены.",
                    dir.display()
                ),
                APP_TITLE,
                MB_YESNO | MB_ICONQUESTION,
            );
            if answer != IDYES {
                return;
            }
        }
        match run_elevated_uninstall() {
            Ok(()) => return,
            Err(e) => {
                message_box(&e, APP_TITLE, MB_OK | MB_ICONERROR);
                return;
            }
        }
    }

    if !args.silent {
        let answer = message_box(
            &format!(
                "Удалить FFPlayer из\n{}\n\nНастройки в %APPDATA%\\FFPlayer будут сохранены.",
                dir.display()
            ),
            APP_TITLE,
            MB_YESNO | MB_ICONQUESTION,
        );
        if answer != IDYES {
            return;
        }
    }

    let player = dir.join("ffplayer.exe");
    if player.exists() {
        // Если exe загружен в память (плеер запущен), открыть его на запись нельзя:
        // удаление файлов всё равно не пройдёт, поэтому просим закрыть программу.
        if fs::OpenOptions::new().write(true).open(&player).is_err() {
            message_box(
                "FFPlayer запущен. Закройте его и повторите удаление.",
                APP_TITLE,
                MB_OK | MB_ICONERROR,
            );
            log_line("удаление отменено: плеер запущен");
            return;
        }
        let _ = Command::new(&player).arg("--unregister").status();
        let _ = Command::new(&player).arg("--unregister-all").status();
    }

    // Ярлыки и запись «Приложений» могли остаться как в профиле пользователя,
    // так и в общих папках (установка для всех пользователей).
    let _ = fs::remove_file(start_menu_dir(false).join("FFPlayer.lnk"));
    let _ = fs::remove_file(start_menu_dir(true).join("FFPlayer.lnk"));
    for desktop in [desktop_dir(false), desktop_dir(true)]
        .into_iter()
        .flatten()
    {
        let _ = fs::remove_file(desktop.join("FFPlayer.lnk"));
    }

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Ok(key) = RegKey::predef(root).open_subkey_with_flags("", KEY_ALL_ACCESS) {
            let _ = key.delete_subkey_all(UNINSTALL_KEY);
        }
    }

    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .map(|n| n.to_string_lossy().eq_ignore_ascii_case("uninstall.exe"))
                .unwrap_or(false)
            {
                continue;
            }
            if path.is_dir() {
                let _ = fs::remove_dir_all(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
    }

    schedule_self_delete(&exe, &dir);
    log_line(&format!("удалено из {}", dir.display()));

    if !args.silent || args.elevated {
        message_box(
            "Программа удалена.\nНастройки в %APPDATA%\\FFPlayer оставлены.",
            APP_TITLE,
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

fn extract(dir: &Path) -> Result<usize, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(PAYLOAD))
        .map_err(|e| format!("повреждён встроенный набор файлов: {e}"))?;
    let mut count = 0;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("ошибка чтения набора: {e}"))?;
        if file.is_dir() {
            continue;
        }
        let name = Path::new(file.name())
            .file_name()
            .map(|n| n.to_os_string())
            .ok_or_else(|| "некорректное имя в наборе".to_string())?;
        let out_path = dir.join(name);
        let mut out = fs::File::create(&out_path)
            .map_err(|e| format!("не удалось записать {}: {e}", out_path.display()))?;
        std::io::copy(&mut file, &mut out)
            .map_err(|e| format!("ошибка распаковки {}: {e}", out_path.display()))?;
        count += 1;
    }
    Ok(count)
}

fn schedule_self_delete(exe: &Path, dir: &Path) {
    let script = std::env::temp_dir().join("ffplayer_cleanup.cmd");
    let body = format!(
        "@echo off\r\n\
         timeout /t 2 /nobreak >nul\r\n\
         del /f /q \"{exe}\"\r\n\
         timeout /t 1 /nobreak >nul\r\n\
         rmdir \"{dir}\"\r\n\
         del /f /q \"%~f0\"\r\n",
        exe = exe.display(),
        dir = dir.display()
    );
    if fs::write(&script, body).is_err() {
        return;
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = Command::new("cmd")
        .arg("/C")
        .arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

fn start_menu_dir(all_users: bool) -> PathBuf {
    let base = if all_users {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
    } else {
        dirs::data_dir().unwrap_or_else(|| PathBuf::from("."))
    };
    base.join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
}

fn write_uninstall_entry(dir: &Path, uninstall_exe: &Path, all_users: bool) -> Result<(), String> {
    let root = if all_users {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    let base = RegKey::predef(root);
    let (key, _) = base
        .create_subkey(UNINSTALL_KEY)
        .map_err(|e| format!("реестр: {e}"))?;
    let player = dir.join("ffplayer.exe");
    let size_kb = dir_size_kb(dir);

    key.set_value("DisplayName", &APP_TITLE)
        .map_err(|e| e.to_string())?;
    key.set_value("DisplayVersion", &APP_VERSION)
        .map_err(|e| e.to_string())?;
    key.set_value("Publisher", &"FFPlayer")
        .map_err(|e| e.to_string())?;
    key.set_value("InstallLocation", &dir.to_string_lossy().to_string())
        .map_err(|e| e.to_string())?;
    key.set_value("DisplayIcon", &format!("{},0", player.display()))
        .map_err(|e| e.to_string())?;
    key.set_value(
        "UninstallString",
        &format!("\"{}\" /uninstall", uninstall_exe.display()),
    )
    .map_err(|e| e.to_string())?;
    key.set_value(
        "QuietUninstallString",
        &format!("\"{}\" /uninstall /S", uninstall_exe.display()),
    )
    .map_err(|e| e.to_string())?;
    key.set_value("NoModify", &1u32)
        .map_err(|e| e.to_string())?;
    key.set_value("NoRepair", &1u32)
        .map_err(|e| e.to_string())?;
    key.set_value("EstimatedSize", &size_kb)
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn dir_size_kb(dir: &Path) -> u32 {
    let mut total: u64 = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    (total / 1024).min(u32::MAX as u64) as u32
}

fn create_shortcut(link: &Path, target: &Path, work_dir: &Path) -> Result<(), String> {
    create_shortcut_impl(link, target, work_dir)
        .map_err(|e| format!("ярлык {}: {e}", link.display()))
}

#[cfg(windows)]
fn create_shortcut_impl(link: &Path, target: &Path, work_dir: &Path) -> Result<(), String> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    if let Some(parent) = link.parent() {
        let _ = fs::create_dir_all(parent);
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell_link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        shell_link
            .SetPath(&HSTRING::from(target.to_string_lossy().as_ref()))
            .map_err(|e| e.to_string())?;
        shell_link
            .SetWorkingDirectory(&HSTRING::from(work_dir.to_string_lossy().as_ref()))
            .map_err(|e| e.to_string())?;
        shell_link
            .SetDescription(&HSTRING::from(APP_TITLE))
            .map_err(|e| e.to_string())?;
        shell_link
            .SetIconLocation(&HSTRING::from(target.to_string_lossy().as_ref()), 0)
            .map_err(|e| e.to_string())?;
        let persist: IPersistFile = shell_link.cast().map_err(|e| e.to_string())?;
        persist
            .Save(&HSTRING::from(link.to_string_lossy().as_ref()), true)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn create_shortcut_impl(_link: &Path, _target: &Path, _work_dir: &Path) -> Result<(), String> {
    Err("ярлыки поддерживаются только в Windows".into())
}

// ---------------------------------------------------------------------------
// Права администратора
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn is_admin() -> bool {
    use windows::Win32::UI::Shell::IsUserAnAdmin;
    unsafe { IsUserAnAdmin().as_bool() }
}

#[cfg(not(windows))]
fn is_admin() -> bool {
    false
}

/// Запускает этот же exe с правами администратора (UAC).
#[cfg(windows)]
fn shell_execute_runas(exe: &Path, params: &str) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = HSTRING::from("runas");
    let file = HSTRING::from(exe.to_string_lossy().as_ref());
    let params_w = HSTRING::from(params);
    let result = unsafe { ShellExecuteW(None, &verb, &file, &params_w, None, SW_SHOWNORMAL) };
    let code = result.0 as isize;
    if code > 32 {
        Ok(())
    } else if code == 5 {
        Err("нужны права администратора: запрос UAC отклонён".into())
    } else {
        Err(format!(
            "не удалось запустить с правами администратора (код {code})"
        ))
    }
}

#[cfg(not(windows))]
fn shell_execute_runas(_exe: &Path, _params: &str) -> Result<(), String> {
    Err("повышение прав поддерживается только в Windows".into())
}

fn run_elevated_install(opts: &InstallOpts) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut params = String::from("/allusers /S /elevated");
    if !opts.desktop {
        params.push_str(" --no-desktop");
    }
    if !opts.start_menu {
        params.push_str(" --no-start-menu");
    }
    if !opts.associations {
        params.push_str(" --no-assoc");
    }
    params.push_str(&format!(" /D=\"{}\"", opts.dir.display()));
    log_line(&format!("перезапуск с правами администратора: {params}"));
    shell_execute_runas(&exe, &params)
}

fn run_elevated_uninstall() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    log_line("перезапуск удаления с правами администратора");
    shell_execute_runas(&exe, "/uninstall /S /elevated")
}

// ---------------------------------------------------------------------------
// Вспомогательное
// ---------------------------------------------------------------------------

const MB_OK: u32 = 0x0000_0000;
const MB_YESNO: u32 = 0x0000_0004;
const MB_ICONERROR: u32 = 0x0000_0010;
const MB_ICONQUESTION: u32 = 0x0000_0020;
const MB_ICONINFORMATION: u32 = 0x0000_0040;
const IDYES: i32 = 6;

fn message_box(text: &str, title: &str, flags: u32) -> i32 {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MESSAGEBOX_STYLE};
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(title),
            MESSAGEBOX_STYLE(flags),
        )
        .0
    }
}

fn log_line(message: &str) {
    let path = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME)
        .join("setup.log");
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{message}");
    }
}
