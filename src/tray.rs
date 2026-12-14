//! Иконка в системном трее и её меню.

use std::sync::OnceLock;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::player::RepeatMode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Open,
    PlayPause,
    Next,
    Prev,
    Repeat(RepeatMode),
    Limit(Option<u32>),
    /// Индекс монитора для полного экрана (None — основной).
    Monitor(Option<u32>),
    Show,
    Hide,
    Quit,
    None,
}

pub struct Tray {
    _icon: TrayIcon,
    play_pause: MenuItem,
    show_item: MenuItem,
    repeat_items: Vec<(CheckMenuItem, RepeatMode)>,
    limit_items: Vec<(CheckMenuItem, Option<u32>)>,
    monitor_items: Vec<(CheckMenuItem, Option<u32>)>,
}

impl Tray {
    pub fn new(monitors: &[String]) -> Result<Tray, String> {
        let menu = Menu::new();

        let open = MenuItem::with_id("open", "Открыть файл…", true, None);
        let play_pause = MenuItem::with_id("playpause", "Пауза", true, None);
        let next = MenuItem::with_id("next", "Следующий файл", true, None);
        let prev = MenuItem::with_id("prev", "Предыдущий файл", true, None);

        let repeat = Submenu::with_id("repeat", "Повтор", true);
        let mut repeat_items = Vec::new();
        for (id, mode, text) in [
            ("repeat-off", RepeatMode::Off, "Выключен"),
            ("repeat-one", RepeatMode::One, "Один файл"),
            ("repeat-all", RepeatMode::All, "Весь список"),
        ] {
            let item = CheckMenuItem::with_id(id, text, true, mode == RepeatMode::Off, None);
            let _ = repeat.append(&item);
            repeat_items.push((item, mode));
        }

        let limit = Submenu::with_id("limit", "Количество повторов", true);
        let mut limit_items = Vec::new();
        for (id, value, text) in [
            ("limit-inf", None, "Бесконечно"),
            ("limit-1", Some(1u32), "1 раз"),
            ("limit-2", Some(2), "2 раза"),
            ("limit-3", Some(3), "3 раза"),
            ("limit-5", Some(5), "5 раз"),
            ("limit-10", Some(10), "10 раз"),
        ] {
            let item = CheckMenuItem::with_id(id, text, true, value.is_none(), None);
            let _ = limit.append(&item);
            limit_items.push((item, value));
        }

        let monitors_menu = Submenu::with_id("monitors", "Экран", true);
        let mut monitor_items = Vec::new();
        let primary = CheckMenuItem::with_id("monitor-primary", "Основной", true, true, None);
        let _ = monitors_menu.append(&primary);
        monitor_items.push((primary, None));
        for (index, label) in monitors.iter().enumerate() {
            let id = format!("monitor-{index}");
            let item = CheckMenuItem::with_id(id.as_str(), label, true, false, None);
            let _ = monitors_menu.append(&item);
            monitor_items.push((item, Some(index as u32)));
        }

        let show_item = MenuItem::with_id("show", "Показать окно", true, None);
        let hide = MenuItem::with_id("hide", "Свернуть в трей", true, None);
        let quit = MenuItem::with_id("quit", "Выход", true, None);

        let separator = PredefinedMenuItem::separator();
        let separator2 = PredefinedMenuItem::separator();

        let items = [
            &open as &dyn tray_icon::menu::IsMenuItem,
            &play_pause,
            &prev,
            &next,
            &separator,
            &repeat,
            &limit,
            &monitors_menu,
            &separator2,
            &show_item,
            &hide,
            &quit,
        ];
        menu.append_items(&items).map_err(|e| e.to_string())?;

        let (rgba, width, height) = app_icon_rgba();
        crate::log::info(&format!("иконка трея: {width}x{height}"));
        let icon = Icon::from_rgba(rgba.clone(), *width, *height).map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("FFPlayer")
            .with_icon(icon)
            .build()
            .map_err(|e| format!("трей: {e}"))?;

        Ok(Tray {
            _icon: tray,
            play_pause,
            show_item,
            repeat_items,
            limit_items,
            monitor_items,
        })
    }

    pub fn sync(
        &mut self,
        mode: RepeatMode,
        limit: Option<u32>,
        monitor: Option<u32>,
        paused: bool,
        visible: bool,
    ) {
        self.play_pause.set_text(if paused {
            "Продолжить"
        } else {
            "Пауза"
        });
        self.show_item.set_enabled(!visible);
        for (item, item_mode) in &self.repeat_items {
            item.set_checked(*item_mode == mode);
        }
        for (item, item_limit) in &self.limit_items {
            item.set_checked(*item_limit == limit);
        }
        for (item, item_monitor) in &self.monitor_items {
            item.set_checked(*item_monitor == monitor);
        }
    }
}

/// Разбирает накопившиеся события меню трея.
pub fn poll() -> Vec<Action> {
    let mut out = Vec::new();
    let receiver = MenuEvent::receiver();
    while let Ok(event) = receiver.try_recv() {
        let action = match event.id.0.as_str() {
            "open" => Action::Open,
            "playpause" => Action::PlayPause,
            "next" => Action::Next,
            "prev" => Action::Prev,
            "repeat-off" => Action::Repeat(RepeatMode::Off),
            "repeat-one" => Action::Repeat(RepeatMode::One),
            "repeat-all" => Action::Repeat(RepeatMode::All),
            "limit-inf" => Action::Limit(None),
            "limit-1" => Action::Limit(Some(1)),
            "limit-2" => Action::Limit(Some(2)),
            "limit-3" => Action::Limit(Some(3)),
            "limit-5" => Action::Limit(Some(5)),
            "limit-10" => Action::Limit(Some(10)),
            "monitor-primary" => Action::Monitor(None),
            other if other.starts_with("monitor-") => other
                .trim_start_matches("monitor-")
                .parse::<u32>()
                .map(|index| Action::Monitor(Some(index)))
                .unwrap_or(Action::None),
            "show" => Action::Show,
            "hide" => Action::Hide,
            "quit" => Action::Quit,
            _ => Action::None,
        };
        if action != Action::None {
            out.push(action);
        }
    }
    out
}

/// Иконка приложения для трея и окна — та же, что встроена в exe: PNG 48×48
/// из assets (декодируется один раз), с запасным вариантом — рисованной иконкой.
pub fn app_icon_rgba() -> &'static (Vec<u8>, u32, u32) {
    static ICON: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    ICON.get_or_init(|| {
        decode_png(include_bytes!("../assets/ffplayer-48.png"))
            .or_else(|| decode_png(include_bytes!("../assets/ffplayer-32.png")))
            .unwrap_or_else(|| (icon_rgba(48), 48, 48))
    })
}

fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buffer.truncate(info.buffer_size());
    Some((buffer, info.width, info.height))
}

/// Простая иконка: тёмный квадрат с красным треугольником «play».
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            let fx = x as f32 / s;
            let fy = y as f32 / s;
            // скруглённый фон
            let corner = 0.12;
            let inside = (fx > 0.06 && fx < 0.94 && fy > 0.06 && fy < 0.94)
                && !(fx < 0.06 + corner
                    && fy < 0.06 + corner
                    && ((0.06 + corner - fx).powi(2) + (0.06 + corner - fy).powi(2)).sqrt()
                        > corner)
                && !(fx > 0.94 - corner
                    && fy < 0.06 + corner
                    && ((fx - (0.94 - corner)).powi(2) + (0.06 + corner - fy).powi(2)).sqrt()
                        > corner)
                && !(fx < 0.06 + corner
                    && fy > 0.94 - corner
                    && ((0.06 + corner - fx).powi(2) + (fy - (0.94 - corner)).powi(2)).sqrt()
                        > corner)
                && !(fx > 0.94 - corner
                    && fy > 0.94 - corner
                    && ((fx - (0.94 - corner)).powi(2) + (fy - (0.94 - corner)).powi(2)).sqrt()
                        > corner);

            if inside {
                data[idx] = 28;
                data[idx + 1] = 30;
                data[idx + 2] = 36;
                data[idx + 3] = 255;
            }

            // треугольник
            let tx = (fx - 0.34) / 0.36;
            let ty = (fy - 0.5).abs() / 0.5;
            if (0.0..=1.0).contains(&tx) && (ty * (1.0 - tx)) <= 0.62 {
                data[idx] = 229;
                data[idx + 1] = 57;
                data[idx + 2] = 53;
                data[idx + 3] = 255;
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_icon_is_decoded_from_png() {
        let (rgba, width, height) = super::app_icon_rgba();
        assert_eq!((*width, *height), (48, 48));
        assert_eq!(rgba.len(), 48 * 48 * 4);
        // Угол иконки прозрачный: скруглённый квадрат не доходит до края.
        assert_eq!(rgba[3], 0);
        // В центре — красный треугольник «play».
        let center = (24 * 48 + 26) * 4;
        assert!(rgba[center] > 140, "ожидался красный треугольник");
    }
}
