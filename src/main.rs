//! FFPlayer — полноэкранный видеоплеер для Windows 10/11 на Rust и FFmpeg.
//!
//! Запуск:  ffplayer.exe [параметры] [файлы…]
//! Параметры:
//!   --fullscreen | --windowed     старт в полноэкранном / оконном режиме
//!   --monitor N                   монитор для полного экрана (1, 2, …)
//!   --repeat off|one|all          режим повтора
//!   --limit N                     сколько раз повторять (0 — бесконечно)
//!   --volume 0..150               громкость в процентах
//!   --filter bilinear|bicubic     фильтр масштабирования
//!   --exit-on-end                 выйти после окончания плейлиста
//!   --register | --unregister     ассоциации файлов в HKCU\Software\Classes
//!   --no-tray                     не создавать иконку в трее
//!   --version | --help

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assoc;
mod audio;
mod config;
mod decoder;
mod ffi;
mod log;
mod player;
mod render;
mod single_instance;
mod tray;

use std::path::PathBuf;
use std::sync::Arc;

use winit::event_loop::EventLoop;

use crate::config::Config;
use crate::player::{Player, RepeatMode, RepeatSettings};

struct Cli {
    files: Vec<PathBuf>,
    fullscreen: Option<bool>,
    monitor: Option<u32>,
    repeat: Option<RepeatMode>,
    limit: Option<Option<u32>>,
    volume: Option<f32>,
    filter: Option<String>,
    exit_on_end: Option<bool>,
    show_tray: Option<bool>,
    register: bool,
    unregister: bool,
    register_all: bool,
    unregister_all: bool,
    version: bool,
    help: bool,
    selftest: bool,
}

impl Cli {
    fn parse() -> Cli {
        let mut cli = Cli {
            files: Vec::new(),
            fullscreen: None,
            monitor: None,
            repeat: None,
            limit: None,
            volume: None,
            filter: None,
            exit_on_end: None,
            show_tray: None,
            register: false,
            unregister: false,
            register_all: false,
            unregister_all: false,
            version: false,
            help: false,
            selftest: false,
        };
        let mut args = std::env::args().skip(1).peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--fullscreen" | "-f" => cli.fullscreen = Some(true),
                "--windowed" | "-w" => cli.fullscreen = Some(false),
                "--monitor" => {
                    if let Some(v) = args.next() {
                        cli.monitor = v.parse::<u32>().ok();
                    }
                }
                "--repeat" => {
                    if let Some(v) = args.next() {
                        cli.repeat = Some(RepeatMode::parse(&v));
                    }
                }
                "--limit" => {
                    if let Some(v) = args.next() {
                        let n: u32 = v.parse().unwrap_or(0);
                        cli.limit = Some(if n == 0 { None } else { Some(n) });
                    }
                }
                "--volume" => {
                    if let Some(v) = args.next() {
                        cli.volume = v.parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.0, 1.5));
                    }
                }
                "--filter" => {
                    if let Some(v) = args.next() {
                        cli.filter = Some(v);
                    }
                }
                "--exit-on-end" => cli.exit_on_end = Some(true),
                "--no-tray" => cli.show_tray = Some(false),
                "--tray" => cli.show_tray = Some(true),
                "--register" => cli.register = true,
                "--unregister" => cli.unregister = true,
                "--register-all" => cli.register_all = true,
                "--unregister-all" => cli.unregister_all = true,
                "--selftest" => cli.selftest = true,
                "--version" | "-V" => cli.version = true,
                "--help" | "-h" => cli.help = true,
                other => {
                    if other.starts_with("--") {
                        log::warn(&format!("неизвестный параметр: {other}"));
                    } else {
                        cli.files.push(PathBuf::from(other));
                    }
                }
            }
        }
        cli
    }
}

#[cfg(windows)]
fn message_box(text: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide: Vec<u16> = std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let title: Vec<u16> = std::ffi::OsStr::new("FFPlayer")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(0, wide.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
fn message_box(text: &str) {
    eprintln!("{text}");
}

/// Автономная проверка декодирования без окна: `ffplayer --selftest file1 file2…`.
/// Декодирует все кадры до конца, пишет в журнал число кадров и скорость.
fn run_selftest(api: &Arc<ffi::Api>, files: &[PathBuf]) {
    use std::collections::VecDeque;
    use std::time::Instant;

    if files.is_empty() {
        log::error("selftest: не указаны файлы");
        return;
    }
    let limits = decoder::PumpLimits {
        max_video: 16,
        audio_high_water: 0.75,
        time_budget: None,
    };
    for file in files {
        let mut line = format!("selftest «{}»: ", file.display());
        match decoder::Demuxer::open(api.clone(), file, 48000) {
            Ok(mut demux) => {
                line.push_str(&demux.info_line());
                let mut q: VecDeque<decoder::OwnedFrame> = VecDeque::new();
                let mut frames: usize = 0;
                let mut audio_frames: u64 = 0;
                let mut eof = false;
                let started = Instant::now();
                while !eof {
                    match demux.pump(None, &mut q, &limits) {
                        Ok(decoder::Pump::Filled) => {
                            frames += q.len();
                            q.clear();
                        }
                        Ok(decoder::Pump::Eof) => {
                            frames += q.len();
                            q.clear();
                            eof = true;
                        }
                        Err(e) => {
                            line.push_str(&format!("; ошибка декодирования: {e}"));
                            eof = true;
                        }
                    }
                    if started.elapsed() > std::time::Duration::from_secs(180) {
                        line.push_str("; таймаут");
                        break;
                    }
                }
                let secs = started.elapsed().as_secs_f64();
                line.push_str(&format!(
                    "; кадров={frames}, время={secs:.2} c, скорость={:.1} fps, длительность={:.2} c",
                    frames as f64 / secs.max(0.001),
                    demux.duration
                ));
                let _ = &mut audio_frames;
                log::info(&line);
            }
            Err(e) => {
                log::error(&format!("selftest «{}»: {e}", file.display()));
            }
        }
    }
}

fn main() {
    log::init();
    let cli = Cli::parse();

    if cli.help {
        let text = "FFPlayer — полноэкранный видеоплеер (Rust + FFmpeg)\n\n\
Использование: ffplayer.exe [параметры] [файлы…]\n\n\
  --fullscreen | --windowed   старт в полноэкранном / оконном режиме\n\
  --monitor N                 монитор для полного экрана (1, 2, …; 0 — основной)\n\
  --repeat off|one|all        режим повтора\n\
  --limit N                   количество повторов (0 — бесконечно)\n\
  --volume 0..150             громкость в процентах\n\
  --filter bilinear|bicubic   фильтр масштабирования\n\
  --exit-on-end               выйти после окончания плейлиста\n\
  --register / --unregister   ассоциации файлов (HKCU\\Software\\Classes)\n\
  --register-all / --unregister-all  ассоциации для всех пользователей (HKLM, нужны права администратора)\n\
  --no-tray                   не создавать иконку в трее\n\
  --version\n\n\
Клавиши: Space — пауза, F/F11 — полный экран, Esc — выйти из полного экрана, \
←/→ — перемотка (Shift — 60 с), ↑/↓ — громкость, R — режим повтора, N/P — следующий/предыдущий, \
H — свернуть в трей, Ctrl+Q — выход.\n";
        log::info(text);
        #[cfg(debug_assertions)]
        print!("{text}");
        return;
    }

    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ffplayer.exe"));

    if cli.register {
        let result = assoc::register(&exe);
        match &result {
            Ok(()) => log::info("регистрация ассоциаций выполнена"),
            Err(e) => {
                log::error(e);
                message_box(e);
            }
        }
        return;
    }
    if cli.register_all {
        let result = assoc::register_all(&exe);
        match &result {
            Ok(()) => log::info("регистрация ассоциаций для всех пользователей выполнена"),
            Err(e) => {
                log::error(e);
                message_box(e);
            }
        }
        return;
    }
    if cli.unregister {
        let result = assoc::unregister();
        match &result {
            Ok(()) => log::info("ассоциации удалены"),
            Err(e) => {
                log::error(e);
                message_box(e);
            }
        }
        return;
    }
    if cli.unregister_all {
        let result = assoc::unregister_all();
        match &result {
            Ok(()) => log::info("ассоциации для всех пользователей удалены"),
            Err(e) => {
                log::error(e);
                message_box(e);
            }
        }
        return;
    }

    // Настройки: конфиг + CLI-переопределения.
    let mut config = Config::load();
    if let Some(fs) = cli.fullscreen {
        config.start_fullscreen = fs;
    }
    if let Some(n) = cli.monitor {
        // В командной строке мониторы считаются с 1, в конфиге — индекс с 0.
        config.monitor = if n == 0 { None } else { Some(n - 1) };
    }
    if let Some(mode) = cli.repeat {
        config.repeat_mode = mode.as_str().to_string();
    }
    if let Some(limit) = cli.limit {
        config.repeat_limit = limit;
    }
    if let Some(volume) = cli.volume {
        config.volume = volume;
    }
    if let Some(filter) = cli.filter {
        config.scale_filter = filter;
    }
    if let Some(exit) = cli.exit_on_end {
        config.exit_on_end = exit;
    }
    if let Some(tray) = cli.show_tray {
        config.show_tray = tray;
    }

    if cli.version {
        let ver = env!("CARGO_PKG_VERSION");
        let line = format!("FFPlayer {ver}");
        log::info(&line);
        #[cfg(debug_assertions)]
        print!("{line}\n");
        if cli.files.is_empty() {
            return;
        }
    }

    log::info(&format!(
        "запуск FFPlayer {} ({}), {}",
        env!("CARGO_PKG_VERSION"),
        exe.display(),
        std::env::consts::OS
    ));

    let api = match ffi::Api::load() {
        Ok(api) => Arc::new(api),
        Err(e) => {
            log::error(&e);
            if !cli.selftest {
                message_box(&e);
            }
            std::process::exit(1);
        }
    };
    api.set_log_level(ffi::AV_LOG_ERROR);
    log::info(&format!("загружен {}", api.version_string()));

    if cli.selftest {
        run_selftest(&api, &cli.files);
        return;
    }

    // Единственный экземпляр: вторая копия передаёт файлы работающей и выходит.
    let (_instance_guard, incoming) = match single_instance::acquire(&cli.files) {
        single_instance::Launch::Primary { guard, incoming } => (Some(guard), Some(incoming)),
        single_instance::Launch::Secondary => {
            log::info("запуск отклонён: FFPlayer уже работает");
            return;
        }
    };

    let audio = match audio::AudioOut::new() {
        Ok(a) => {
            log::info(&format!(
                "аудиовыход: {} Гц, {} каналов",
                a.rate, a.channels
            ));
            Some(a)
        }
        Err(e) => {
            log::warn(&format!("звук недоступен ({e}), видео пойдёт без звука"));
            None
        }
    };

    let filter = if config.scale_filter.eq_ignore_ascii_case("bicubic") {
        ffi::SWS_BICUBIC
    } else {
        ffi::SWS_BILINEAR
    };

    let repeat = RepeatSettings {
        mode: RepeatMode::parse(&config.repeat_mode),
        limit: config.repeat_limit,
    };
    let volume = config.volume;
    let show_tray = config.show_tray;
    let fullscreen = config.start_fullscreen;

    let player = Player::new(api, audio, filter, repeat, volume);
    if let Some(a) = &player.audio {
        a.set_volume(volume);
    }

    let event_loop = match EventLoop::new() {
        Ok(el) => el,
        Err(e) => {
            let msg = format!("не удалось создать цикл событий: {e}");
            log::error(&msg);
            message_box(&msg);
            std::process::exit(1);
        }
    };
    event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);

    let _ = show_tray;
    let _ = fullscreen;
    let mut app = app::App::new(player, config, cli.files, incoming);
    if let Err(e) = event_loop.run_app(&mut app) {
        log::error(&format!("цикл событий завершился с ошибкой: {e}"));
    }
}
