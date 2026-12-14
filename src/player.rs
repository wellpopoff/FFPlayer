//! Состояние плеера: плейлист, режимы повтора, часы A/V, шаг воспроизведения.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::audio::AudioOut;
use crate::decoder::{Demuxer, OwnedFrame, Pump, PumpLimits, VIDEO_QUEUE_MAX};
use crate::ffi::Api;
use crate::render::Renderer;

const AUDIO_HIGH_WATER: f64 = 0.75;
const AUDIO_LOOKAHEAD: f64 = 0.55;
const VIDEO_LOOKAHEAD: f64 = 0.20;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RepeatMode {
    Off,
    One,
    All,
}

impl RepeatMode {
    pub fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "Повтор выключен",
            RepeatMode::One => "Повтор файла",
            RepeatMode::All => "Повтор списка",
        }
    }

    pub fn next(self) -> RepeatMode {
        match self {
            RepeatMode::Off => RepeatMode::One,
            RepeatMode::One => RepeatMode::All,
            RepeatMode::All => RepeatMode::Off,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RepeatMode::Off => "off",
            RepeatMode::One => "one",
            RepeatMode::All => "all",
        }
    }

    pub fn parse(s: &str) -> RepeatMode {
        match s {
            "one" => RepeatMode::One,
            "all" => RepeatMode::All,
            _ => RepeatMode::Off,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RepeatSettings {
    pub mode: RepeatMode,
    pub limit: Option<u32>,
}

impl RepeatSettings {
    pub fn label(&self) -> String {
        let count = match self.limit {
            Some(n) => format!("{n} раз(а)"),
            None => "бесконечно".to_string(),
        };
        format!("{} ({count})", self.mode.label())
    }
}

pub enum Step {
    /// Ничего делать не нужно (нет файла или пауза).
    Idle,
    /// Показан новый кадр — нужно перерисовать окно.
    Frame,
    /// Подождать указанное время и вызвать шаг снова.
    Wait(Duration),
    /// Плейлист закончился.
    End,
}

pub struct Player {
    pub api: Arc<Api>,
    pub audio: Option<AudioOut>,
    renderer: Renderer,
    demux: Option<Demuxer>,
    video_q: VecDeque<OwnedFrame>,
    last_frame: Option<OwnedFrame>,
    playlist: Vec<PathBuf>,
    index: usize,
    pub repeat: RepeatSettings,
    pass_count: u32,
    cycle_count: u32,
    pub paused: bool,
    pub volume: f32,
    seek_origin: f64,
    wall_base: f64,
    wall_start: Option<Instant>,
    /// Если аудиоустройство не отдаёт звук (занято/отключено), часы переключаются
    /// на системное время, иначе картинка замирает на первом кадре.
    audio_clock_disabled: bool,
    audio_idle_since: Option<Instant>,
    pub has_video: bool,
    pub has_audio: bool,
    pub duration: f64,
    pub finished: bool,
    dirty: bool,
    eof_reached: bool,
    pub last_error: Option<String>,
    pub source_name: String,
}

impl Player {
    pub fn new(
        api: Arc<Api>,
        audio: Option<AudioOut>,
        filter: i32,
        repeat: RepeatSettings,
        volume: f32,
    ) -> Player {
        Player {
            api: api.clone(),
            audio,
            renderer: Renderer::new(api, filter),
            demux: None,
            video_q: VecDeque::new(),
            last_frame: None,
            playlist: Vec::new(),
            index: 0,
            repeat,
            pass_count: 0,
            cycle_count: 0,
            paused: false,
            volume,
            seek_origin: 0.0,
            wall_base: 0.0,
            wall_start: None,
            audio_clock_disabled: false,
            audio_idle_since: None,
            has_video: false,
            has_audio: false,
            duration: 0.0,
            finished: false,
            dirty: false,
            eof_reached: false,
            last_error: None,
            source_name: String::new(),
        }
    }

    pub fn set_playlist(&mut self, paths: Vec<PathBuf>, start: usize) -> Result<(), String> {
        self.playlist = paths;
        self.cycle_count = 0;
        self.index = start.min(self.playlist.len().saturating_sub(1));
        self.finished = false;
        self.open_index(self.index)
    }

    pub fn queue_file(&mut self, path: PathBuf) {
        if self.demux.is_none() {
            self.playlist = vec![path.clone()];
            self.index = 0;
            let _ = self.open_index(0);
            return;
        }
        if !self.playlist.contains(&path) {
            self.playlist.push(path);
        }
    }

    fn open_index(&mut self, idx: usize) -> Result<(), String> {
        let path = match self.playlist.get(idx) {
            Some(p) => p.clone(),
            None => return Err("плейлист пуст".into()),
        };
        self.index = idx;
        self.pass_count = 0;
        self.open_file(&path)
    }

    fn open_file(&mut self, path: &Path) -> Result<(), String> {
        let out_rate = self.audio.as_ref().map(|a| a.rate).unwrap_or(48000);
        let demux = Demuxer::open(self.api.clone(), path, out_rate)?;

        self.has_video = demux.video.is_some();
        self.has_audio = demux.audio.is_some();
        self.duration = demux.duration;
        self.source_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        if self.has_audio {
            if let Some(a) = &self.audio {
                a.reset();
            }
        }
        crate::log::info(&format!(
            "открыт файл «{}»: видео={} аудио={} длительность={:.2} c",
            path.display(),
            self.has_video,
            self.has_audio,
            self.duration
        ));

        self.demux = Some(demux);
        self.video_q.clear();
        // Кадр с прошлого прохода/файла намеренно оставляем на экране: иначе
        // между концом файла и первым кадром повтора мелькает чёрный кадр.
        self.eof_reached = false;
        self.paused = false;
        self.seek_origin = 0.0;
        self.wall_base = 0.0;
        self.wall_start = Some(Instant::now());
        self.audio_clock_disabled = false;
        self.audio_idle_since = None;
        if let Some(a) = &self.audio {
            a.set_playing(true);
        }
        self.dirty = true;
        Ok(())
    }

    pub fn reopen_current(&mut self) -> Result<(), String> {
        let path = self
            .playlist
            .get(self.index)
            .cloned()
            .ok_or_else(|| "нет текущего файла".to_string())?;
        self.open_file(&path)
    }

    pub fn has_media(&self) -> bool {
        self.demux.is_some()
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    fn frame_time(&self, frame: &OwnedFrame) -> f64 {
        match &self.demux {
            Some(d) => d.video_pts(frame).unwrap_or(0.0),
            None => 0.0,
        }
    }

    pub fn clock(&self) -> f64 {
        if self.has_audio && !self.audio_clock_disabled {
            if let Some(a) = &self.audio {
                return self.seek_origin + a.played_secs();
            }
        }
        self.wall_base
            + self
                .wall_start
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.0)
    }

    pub fn position(&self) -> f64 {
        if let Some(frame) = &self.last_frame {
            let t = self.frame_time(frame);
            if t > 0.0 && !self.has_audio {
                return t;
            }
        }
        self.clock().max(0.0)
    }

    pub fn progress(&self) -> f64 {
        if self.duration > 0.0 {
            (self.position() / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.demux.is_none() {
            return;
        }
        self.paused = !self.paused;
        let now = self.clock();
        // Часы на Instant нужны в любом случае: они же страхуют от «молчащего»
        // аудиоустройства.
        self.wall_base = now;
        if self.paused {
            self.wall_start = None;
            if self.has_audio {
                if let Some(a) = &self.audio {
                    a.set_playing(false);
                }
                self.seek_origin = now;
            }
        } else {
            self.wall_start = Some(Instant::now());
            if self.has_audio {
                if let Some(a) = &self.audio {
                    a.set_playing(true);
                }
            }
        }
        self.dirty = true;
    }

    pub fn seek_to(&mut self, pos: f64) {
        let target = pos.clamp(0.0, self.duration.max(0.0));
        if let Some(demux) = &mut self.demux {
            if let Err(e) = demux.seek(target) {
                self.last_error = Some(e);
                return;
            }
        }
        self.video_q.clear();
        self.seek_origin = target;
        self.wall_base = target;
        self.wall_start = if self.paused {
            None
        } else {
            Some(Instant::now())
        };
        if self.has_audio {
            if let Some(a) = &self.audio {
                a.reset();
                a.set_playing(!self.paused);
            }
        }
        self.eof_reached = false;
        self.finished = false;
        self.dirty = true;
    }

    pub fn seek_by(&mut self, delta: f64) {
        self.seek_to(self.position() + delta);
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.5);
        if let Some(a) = &self.audio {
            a.set_volume(self.volume);
        }
        self.dirty = true;
    }

    pub fn adjust_volume(&mut self, delta: f32) {
        self.set_volume(self.volume + delta);
    }

    pub fn cycle_repeat(&mut self) {
        self.repeat.mode = self.repeat.mode.next();
        crate::log::info(&format!("режим повтора: {}", self.repeat.label()));
    }

    pub fn set_repeat(&mut self, settings: RepeatSettings) {
        self.repeat = settings;
    }

    pub fn next_track(&mut self) -> bool {
        if self.playlist.is_empty() {
            return false;
        }
        if self.index + 1 < self.playlist.len() {
            return self.open_index(self.index + 1).is_ok();
        }
        if self.repeat.mode == RepeatMode::All {
            self.cycle_count += 1;
            if let Some(limit) = self.repeat.limit {
                if self.cycle_count >= limit {
                    self.finished = true;
                    return false;
                }
            }
            return self.open_index(0).is_ok();
        }
        false
    }

    pub fn prev_track(&mut self) -> bool {
        if self.playlist.is_empty() {
            return false;
        }
        if self.index > 0 {
            return self.open_index(self.index - 1).is_ok();
        }
        self.open_index(self.playlist.len() - 1).is_ok()
    }

    fn handle_eof(&mut self) -> Step {
        match self.repeat.mode {
            RepeatMode::One => {
                self.pass_count += 1;
                let allowed = match self.repeat.limit {
                    Some(n) => self.pass_count < n,
                    None => true,
                };
                if allowed {
                    if let Err(e) = self.reopen_current() {
                        self.last_error = Some(e);
                        self.finished = true;
                        return Step::End;
                    }
                    crate::log::info(&format!(
                        "повтор файла: проход {} из {}",
                        self.pass_count + 1,
                        self.repeat
                            .limit
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "∞".into())
                    ));
                    return Step::Frame;
                }
                if self.next_track() {
                    Step::Frame
                } else {
                    self.finished = true;
                    Step::End
                }
            }
            RepeatMode::All | RepeatMode::Off => {
                if self.next_track() {
                    Step::Frame
                } else {
                    self.finished = true;
                    Step::End
                }
            }
        }
    }

    /// Выполняет один шаг воспроизведения. Вызывается из цикла событий окна.
    pub fn step(&mut self) -> Step {
        if self.demux.is_none() {
            return Step::Idle;
        }
        if self.paused {
            return Step::Idle;
        }

        // Страховка: если в буфере есть звук, но устройство не отдаёт ни одного
        // кадра, часы по звуку не сдвинутся и видео замрёт. Через 1.5 с
        // переключаемся на системное время.
        if self.has_audio && !self.audio_clock_disabled {
            let silent = self
                .audio
                .as_ref()
                .map(|a| a.played_secs() <= 0.0 && a.buffered_secs() > 0.25)
                .unwrap_or(false);
            if silent {
                let since = *self.audio_idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_millis(1500) {
                    self.audio_clock_disabled = true;
                    let pos = self.clock();
                    self.wall_base = pos;
                    self.wall_start = Some(Instant::now());
                    crate::log::warn(
                        "аудиоустройство не отдаёт звук — часы переведены на системное время",
                    );
                }
            } else {
                self.audio_idle_since = None;
            }
        }
        let clock = self.clock();
        let need_video = self.has_video
            && (self.video_q.is_empty()
                || self.video_q.len() < 3
                || self
                    .video_q
                    .back()
                    .map(|f| self.frame_time(f))
                    .unwrap_or(0.0)
                    < clock + VIDEO_LOOKAHEAD);
        let need_audio = self.has_audio
            && self
                .audio
                .as_ref()
                .map(|a| a.buffered_secs() < AUDIO_LOOKAHEAD)
                .unwrap_or(false);

        if (need_video || need_audio) && !self.eof_reached {
            let limits = PumpLimits {
                max_video: VIDEO_QUEUE_MAX.min(4),
                audio_high_water: AUDIO_HIGH_WATER,
            };
            let mut pump_result = Ok(Pump::Filled);
            let audio_ref = self.audio.as_mut();
            if let Some(demux) = &mut self.demux {
                pump_result = demux.pump(audio_ref, &mut self.video_q, &limits);
            }
            match pump_result {
                Ok(Pump::Eof) => self.eof_reached = true,
                Ok(Pump::Filled) => {}
                Err(e) => {
                    self.last_error = Some(e.clone());
                    crate::log::warn(&e);
                    self.eof_reached = true;
                }
            }
        }

        if self.eof_reached
            && self.video_q.is_empty()
            && (!self.has_audio
                || self
                    .audio
                    .as_ref()
                    .map(|a| a.buffered_secs() < 0.05)
                    .unwrap_or(true))
        {
            return self.handle_eof();
        }

        let clock = self.clock();
        let mut presented = false;
        while let Some(front) = self.video_q.front() {
            let ts = self.frame_time(front);
            if ts <= clock + 0.002 {
                let frame = self.video_q.pop_front().unwrap();
                self.last_frame = Some(frame);
                presented = true;
            } else {
                let wait = (ts - clock).clamp(0.001, 0.05);
                if presented {
                    self.dirty = true;
                    return Step::Frame;
                }
                return Step::Wait(Duration::from_secs_f64(wait));
            }
        }
        if presented {
            self.dirty = true;
            return Step::Frame;
        }
        if self.has_video {
            return Step::Wait(Duration::from_millis(8));
        }
        // Только аудио: просыпаемся, чтобы вовремя докормить буфер.
        Step::Wait(Duration::from_millis(40))
    }

    pub fn draw_to(&mut self, win_w: u32, win_h: u32, out: &mut Vec<u32>) {
        match &self.last_frame {
            Some(frame) => self.renderer.draw(frame, win_w, win_h, out),
            None => {
                let need = (win_w as usize) * (win_h as usize);
                if out.len() != need {
                    out.clear();
                    out.resize(need, 0);
                } else {
                    out.fill(0);
                }
            }
        }
    }

    pub fn status_line(&self) -> String {
        let pos = format_time(self.position());
        let dur = if self.duration > 0.0 {
            format_time(self.duration)
        } else {
            "--:--".to_string()
        };
        let pause = if self.paused { "⏸ " } else { "" };
        format!(
            "{pause}{}  {pos} / {dur}  ·  {}  ·  громкость {}%",
            self.source_name,
            self.repeat.label(),
            (self.volume * 100.0).round() as i32
        )
    }
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{format_time, RepeatMode};

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(5.4), "0:05");
        assert_eq!(format_time(65.0), "1:05");
        assert_eq!(format_time(3725.0), "1:02:05");
    }

    #[test]
    fn repeat_modes_cycle() {
        assert_eq!(RepeatMode::Off.next(), RepeatMode::One);
        assert_eq!(RepeatMode::One.next(), RepeatMode::All);
        assert_eq!(RepeatMode::All.next(), RepeatMode::Off);
        assert_eq!(RepeatMode::parse("one"), RepeatMode::One);
        assert_eq!(RepeatMode::parse("all"), RepeatMode::All);
        assert_eq!(RepeatMode::parse("unknown"), RepeatMode::Off);
    }
}
