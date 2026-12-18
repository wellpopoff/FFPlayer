//! Окно winit: полноэкранный режим, вывод кадра через softbuffer, клавиатура,
//! события меню трея, автоматическое скрытие курсора.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use softbuffer::{Context as SbContext, Surface as SbSurface};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Icon, Window, WindowId};

use crate::config::Config;
use crate::player::{Player, Step};
use crate::tray::{self, Action, Tray};

const CURSOR_HIDE_DELAY: Duration = Duration::from_secs(3);
const OVERLAY_DURATION: Duration = Duration::from_millis(1600);

pub struct App {
    pub player: Player,
    pub config: Config,
    window: Option<Arc<Window>>,
    sb_context: Option<SbContext<Arc<Window>>>,
    surface: Option<SbSurface<Arc<Window>, Arc<Window>>>,
    surface_size: Option<(u32, u32)>,
    last_title: String,
    timer_raised: bool,
    tray: Option<Tray>,
    cursor_hidden: bool,
    last_activity: Instant,
    overlay_until: Option<Instant>,
    pending: Vec<PathBuf>,
    /// Запросы от повторных запусков плеера (путь к файлу или пустой список).
    incoming: Option<Receiver<Vec<PathBuf>>>,
    opened: bool,
    modifiers: ModifiersState,
    awake: bool,
    quit: bool,
    /// Громкость до нажатия «m» (mute), чтобы вернуть её обратно.
    saved_volume: f32,
    /// Воспроизведение было поставлено на паузу при скрытии окна в трей.
    paused_by_hide: bool,
}

impl App {
    pub fn new(
        player: Player,
        config: Config,
        pending: Vec<PathBuf>,
        incoming: Option<Receiver<Vec<PathBuf>>>,
    ) -> App {
        App {
            player,
            config,
            window: None,
            sb_context: None,
            surface: None,
            surface_size: None,
            last_title: String::new(),
            timer_raised: false,
            tray: None,
            cursor_hidden: false,
            last_activity: Instant::now(),
            overlay_until: None,
            pending,
            incoming,
            opened: false,
            modifiers: ModifiersState::empty(),
            awake: false,
            quit: false,
            saved_volume: 1.0,
            paused_by_hide: false,
        }
    }

    fn ensure_window(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let (icon_rgba, icon_w, icon_h) = crate::tray::app_icon_rgba();
        let mut attrs = Window::default_attributes()
            .with_title("FFPlayer")
            .with_window_icon(Icon::from_rgba(icon_rgba.clone(), *icon_w, *icon_h).ok());
        let monitor = self
            .config
            .monitor
            .and_then(|index| el.available_monitors().nth(index as usize));
        if let (Some(index), None) = (self.config.monitor, monitor.as_ref()) {
            crate::log::warn(&format!(
                "монитор {} не найден — используется основной",
                index + 1
            ));
        }
        if self.config.start_fullscreen {
            match &monitor {
                Some(m) => {
                    let s = m.size();
                    crate::log::info(&format!(
                        "полный экран: монитор {}×{} ({})",
                        s.width,
                        s.height,
                        m.name().unwrap_or_else(|| "?".into())
                    ));
                }
                None => crate::log::info("полный экран: основной монитор"),
            }
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(monitor)));
        }
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                crate::log::error(&format!("не удалось создать окно: {e}"));
                el.exit();
                return;
            }
        };

        match SbContext::new(window.clone()) {
            Ok(ctx) => match SbSurface::new(&ctx, window.clone()) {
                Ok(surface) => {
                    self.sb_context = Some(ctx);
                    self.surface = Some(surface);
                }
                Err(e) => crate::log::error(&format!("surface: {e}")),
            },
            Err(e) => crate::log::error(&format!("softbuffer: {e}")),
        }

        if self.config.show_tray {
            let monitor_labels: Vec<String> = el
                .available_monitors()
                .enumerate()
                .map(|(index, m)| {
                    let size = m.size();
                    format!("Монитор {} · {}×{}", index + 1, size.width, size.height)
                })
                .collect();
            match Tray::new(&monitor_labels) {
                Ok(tray) => self.tray = Some(tray),
                Err(e) => crate::log::warn(&format!("трей недоступен: {e}")),
            }
        }

        self.window = Some(window);
        self.update_tray();

        if !self.opened {
            self.opened = true;
            let files = std::mem::take(&mut self.pending);
            if !files.is_empty() {
                self.open_paths(files);
            }
        }
    }

    fn present(&mut self) {
        let (Some(window), Some(surface)) = (self.window.clone(), self.surface.as_mut()) else {
            return;
        };
        // Свёрнутое в трей окно не рисуем — незачем тратить CPU на скрытую поверхность.
        if !window.is_visible().unwrap_or(true) {
            return;
        }
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if self.surface_size != Some((size.width, size.height)) {
            if let Err(e) = surface.resize(w, h) {
                crate::log::warn(&format!("resize: {e}"));
                return;
            }
            self.surface_size = Some((size.width, size.height));
        }
        let mut buffer = match surface.buffer_mut() {
            Ok(b) => b,
            Err(e) => {
                crate::log::warn(&format!("буфер отрисовки: {e}"));
                return;
            }
        };
        let need = (size.width as usize) * (size.height as usize);
        if buffer.len() < need {
            return;
        }
        // Рисуем сразу в буфер поверхности — без лишней копии полного кадра.
        let pixels: &mut [u32] = &mut buffer[..need];
        self.player.draw_to(size.width, size.height, pixels);
        if let Some(until) = self.overlay_until {
            if Instant::now() < until {
                draw_progress(pixels, size.width, size.height, self.player.progress());
            } else {
                self.overlay_until = None;
            }
        }
        if let Err(e) = buffer.present() {
            crate::log::warn(&format!("present: {e}"));
        }
        let title = format!("FFPlayer — {}", self.player.status_line());
        if title != self.last_title {
            window.set_title(&title);
            self.last_title = title;
        }
    }

    fn is_fullscreen(&self) -> bool {
        self.window
            .as_ref()
            .map(|w| w.fullscreen().is_some())
            .unwrap_or(false)
    }

    fn toggle_fullscreen(&mut self, el: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            if window.fullscreen().is_some() {
                window.set_fullscreen(None);
                window.set_cursor_visible(true);
                self.cursor_hidden = false;
            } else {
                let monitor = self
                    .config
                    .monitor
                    .and_then(|index| el.available_monitors().nth(index as usize));
                window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
            }
        }
    }

    fn hide_to_tray(&mut self) {
        // Скрытое окно не должно продолжать озвучивать видео: ставим на паузу,
        // а при следующем показе окна продолжим с того же места.
        if !self.player.paused && self.player.has_media() {
            self.player.toggle_pause();
            self.paused_by_hide = true;
        }
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        self.update_tray();
    }

    fn show_window(&mut self) {
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.focus_window();
            self.last_activity = Instant::now();
        }
        if self.paused_by_hide {
            self.paused_by_hide = false;
            if self.player.paused {
                self.player.toggle_pause();
                self.update_tray();
            }
        }
        // Пока окно было скрыто, кадры не выводились — перерисовываем текущий.
        self.player.mark_dirty();
        self.request_redraw();
    }

    fn open_paths(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if self.config.last_playlist.is_empty() {
            self.config.last_playlist = files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
        }
        if let Some(parent) = files[0].parent() {
            self.config.last_dir = Some(parent.to_string_lossy().into_owned());
        }
        if let Err(e) = self.player.set_playlist(files, 0) {
            crate::log::error(&e);
            self.player.last_error = Some(e);
        }
        self.update_tray();
        self.request_redraw();
    }

    fn open_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter(
            "Видео и аудио",
            &[
                "mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "m4v", "mpg", "mpeg", "ts",
                "m2ts", "ogv", "3gp", "vob", "rmvb", "asf", "mts", "divx", "m4a", "mp3", "flac",
                "wav", "aac", "ogg", "opus", "m4b",
            ],
        );
        if let Some(dir) = &self.config.last_dir {
            dialog = dialog.set_directory(dir);
        }
        if let Some(files) = dialog.pick_files() {
            self.open_paths(files);
        }
    }

    fn request_redraw(&mut self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn update_tray(&mut self) {
        let paused = self.player.paused;
        let visible = self
            .window
            .as_ref()
            .map(|w| w.is_visible().unwrap_or(true))
            .unwrap_or(true);
        if let Some(tray) = &mut self.tray {
            tray.sync(
                self.player.repeat.mode,
                self.player.repeat.limit,
                self.config.monitor,
                paused,
                visible,
            );
        }
    }

    fn handle_action(&mut self, action: Action, el: &ActiveEventLoop) {
        match action {
            Action::Open => self.open_dialog(),
            Action::PlayPause => {
                self.player.toggle_pause();
                self.show_overlay();
            }
            Action::Next => {
                if self.player.next_track() {
                    self.request_redraw();
                }
            }
            Action::Prev => {
                if self.player.prev_track() {
                    self.request_redraw();
                }
            }
            Action::Repeat(mode) => {
                let mut settings = self.player.repeat;
                settings.mode = mode;
                self.player.set_repeat(settings);
                self.config.sync_repeat(settings);
                self.update_tray();
            }
            Action::Limit(limit) => {
                let mut settings = self.player.repeat;
                settings.limit = limit;
                self.player.set_repeat(settings);
                self.config.sync_repeat(settings);
                self.update_tray();
            }
            Action::Monitor(index) => {
                self.config.monitor = index;
                self.config.save();
                if self.is_fullscreen() {
                    let monitor = index.and_then(|i| el.available_monitors().nth(i as usize));
                    if let Some(window) = &self.window {
                        window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                    }
                    self.player.mark_dirty();
                    self.request_redraw();
                }
                crate::log::info(&format!(
                    "монитор полного экрана: {}",
                    index
                        .map(|i| (i + 1).to_string())
                        .unwrap_or_else(|| "основной".into())
                ));
                self.update_tray();
            }
            Action::Show => self.show_window(),
            Action::Hide => self.hide_to_tray(),
            Action::Quit => {
                self.quit = true;
                el.exit();
            }
            Action::None => {}
        }
        self.update_tray();
    }

    fn show_overlay(&mut self) {
        self.overlay_until = Some(Instant::now() + OVERLAY_DURATION);
        self.request_redraw();
    }

    fn handle_key(&mut self, event: winit::event::KeyEvent, el: &ActiveEventLoop) {
        if event.state != ElementState::Pressed {
            return;
        }
        let shift = self.modifiers.shift_key();
        let ctrl = self.modifiers.control_key();
        let mut redraw = false;

        match &event.logical_key {
            Key::Named(NamedKey::Space) => {
                self.player.toggle_pause();
                self.show_overlay();
                self.update_tray();
            }
            Key::Named(NamedKey::Escape) => {
                if self.is_fullscreen() {
                    self.toggle_fullscreen(el);
                } else if self.config.close_to_tray {
                    self.hide_to_tray();
                } else {
                    el.exit();
                }
            }
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(el),
            Key::Named(NamedKey::ArrowRight) => {
                let step = if shift { 60.0 } else { 5.0 };
                self.player.seek_by(step);
                self.show_overlay();
                redraw = true;
            }
            Key::Named(NamedKey::ArrowLeft) => {
                let step = if shift { 60.0 } else { 5.0 };
                self.player.seek_by(-step);
                self.show_overlay();
                redraw = true;
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.player.adjust_volume(0.05);
                self.show_overlay();
                self.update_tray();
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.player.adjust_volume(-0.05);
                self.show_overlay();
                self.update_tray();
            }
            Key::Named(NamedKey::Home) => {
                self.player.seek_to(0.0);
                self.show_overlay();
                redraw = true;
            }
            Key::Named(NamedKey::End) => {
                let dur = self.player.duration;
                self.player.seek_to(dur);
                self.show_overlay();
                redraw = true;
            }
            Key::Named(NamedKey::PageDown) => {
                if self.player.next_track() {
                    redraw = true;
                }
            }
            Key::Named(NamedKey::PageUp) => {
                if self.player.prev_track() {
                    redraw = true;
                }
            }
            Key::Character(ch) => match ch.to_lowercase().as_str() {
                "f" => self.toggle_fullscreen(el),
                "r" => {
                    self.player.cycle_repeat();
                    self.config.sync_repeat(self.player.repeat);
                    self.update_tray();
                    self.show_overlay();
                }
                "n" => {
                    if self.player.next_track() {
                        redraw = true;
                    }
                }
                "p" => {
                    if self.player.prev_track() {
                        redraw = true;
                    }
                }
                "h" => self.hide_to_tray(),
                "m" => {
                    // Нормальный mute: запоминаем громкость и возвращаем её обратно.
                    if self.player.volume > 0.001 {
                        self.saved_volume = self.player.volume;
                        self.player.set_volume(0.0);
                    } else {
                        self.player.set_volume(if self.saved_volume > 0.0 {
                            self.saved_volume
                        } else {
                            1.0
                        });
                    }
                    self.show_overlay();
                    self.update_tray();
                }
                "q" if ctrl => {
                    self.quit = true;
                    el.exit();
                }
                _ => {}
            },
            _ => {}
        }

        if redraw {
            self.request_redraw();
        }
        if !event.repeat {
            self.last_activity = Instant::now();
        }
    }

    fn step_player(&mut self, el: &ActiveEventLoop) -> Option<Duration> {
        match self.player.step() {
            Step::Idle => {
                if self.player.paused && self.player.has_media() {
                    return Some(Duration::from_millis(200));
                }
                None
            }
            Step::Frame => {
                self.request_redraw();
                Some(Duration::from_millis(2))
            }
            Step::Wait(d) => {
                if self.player.take_dirty() {
                    self.request_redraw();
                }
                Some(d)
            }
            Step::End => {
                self.request_redraw();
                if self.config.exit_on_end {
                    self.quit = true;
                    el.exit();
                    None
                } else {
                    crate::log::info("плейлист закончен");
                    None
                }
            }
        }
    }

    fn keep_awake(&mut self, active: bool) {
        if self.awake == active {
            return;
        }
        self.awake = active;
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Power::{
                SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
            };
            let flags = if active {
                ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            unsafe {
                SetThreadExecutionState(flags);
            }
        }
    }

    fn handle_dropped(&mut self, path: PathBuf) {
        self.player.queue_file(path);
        self.request_redraw();
    }

    fn save(&mut self) {
        self.config.sync_repeat(self.player.repeat);
        self.config.volume = self.player.volume;
        self.config.save();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if !self.timer_raised {
            // Точность ожидания событий на Windows по умолчанию ~15.6 мс — для
            // ровного показа кадров 30/60 fps этого мало.
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::Media::timeBeginPeriod(1);
            }
            self.timer_raised = true;
        }
        self.ensure_window(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if Some(id) != self.window.as_ref().map(|w| w.id()) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.config.close_to_tray {
                    self.hide_to_tray();
                } else {
                    self.quit = true;
                    el.exit();
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.player.mark_dirty();
                self.present();
            }
            WindowEvent::RedrawRequested => {
                self.present();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.handle_key(event, el);
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.modifiers = mods.state();
            }
            WindowEvent::CursorMoved { .. } => {
                self.last_activity = Instant::now();
                if self.cursor_hidden {
                    if let Some(window) = &self.window {
                        window.set_cursor_visible(true);
                    }
                    self.cursor_hidden = false;
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.last_activity = Instant::now();
                if self.is_fullscreen() {
                    self.player.toggle_pause();
                    self.show_overlay();
                    self.update_tray();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 100.0,
                };
                self.player.adjust_volume(dy * 0.05);
                self.show_overlay();
                self.update_tray();
            }
            WindowEvent::DroppedFile(path) => {
                self.handle_dropped(path);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.ensure_window(el);

        // Вторая копия плеера передала файлы (или просто попросила показать окно).
        let mut requests: Vec<Vec<PathBuf>> = Vec::new();
        if let Some(rx) = &self.incoming {
            while let Ok(paths) = rx.try_recv() {
                requests.push(paths);
            }
        }
        for paths in requests {
            if paths.is_empty() {
                self.show_window();
            } else {
                self.open_paths(paths);
                self.show_window();
            }
            self.request_redraw();
        }

        for action in tray::poll() {
            self.handle_action(action, el);
        }
        if self.quit {
            el.exit();
            return;
        }

        let playing = self.player.has_media() && !self.player.paused;
        self.keep_awake(playing);

        if self.is_fullscreen()
            && !self.cursor_hidden
            && self.last_activity.elapsed() > CURSOR_HIDE_DELAY
        {
            if let Some(window) = &self.window {
                window.set_cursor_visible(false);
            }
            self.cursor_hidden = true;
        }

        match self.step_player(el) {
            Some(wait) => el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + wait)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if self.timer_raised {
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::Media::timeEndPeriod(1);
            }
            self.timer_raised = false;
        }
        self.save();
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
        crate::log::info(&format!(
            "показано кадров: {}, пропущено: {}",
            self.player.frames_shown, self.player.frames_dropped
        ));
        crate::log::info("выход");
    }
}

fn draw_progress(buf: &mut [u32], w: u32, h: u32, progress: f64) {
    if w == 0 || h == 0 {
        return;
    }
    let bar_h = (h / 140).max(2);
    let y0 = h.saturating_sub(bar_h + h / 30);
    for y in y0..(y0 + bar_h).min(h) {
        for x in 0..w {
            let idx = (y as usize) * (w as usize) + x as usize;
            if idx < buf.len() {
                buf[idx] = 0x0040_4040;
            }
        }
    }
    let filled = (w as f64 * progress.clamp(0.0, 1.0)) as u32;
    for y in y0..(y0 + bar_h).min(h) {
        for x in 0..filled.min(w) {
            let idx = (y as usize) * (w as usize) + x as usize;
            if idx < buf.len() {
                buf[idx] = 0x00e53935;
            }
        }
    }
}
