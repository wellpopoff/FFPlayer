//! Демуксинг и декодирование через FFmpeg: видео- и аудиопотоки, seek, сброс.

use std::collections::VecDeque;
use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::audio::AudioOut;
use crate::ffi::*;

pub const VIDEO_QUEUE_MAX: usize = 24;

pub struct OwnedFrame {
    api: Arc<Api>,
    ptr: *mut AVFrame,
}

impl OwnedFrame {
    fn new(api: Arc<Api>, ptr: *mut AVFrame) -> Self {
        OwnedFrame { api, ptr }
    }

    pub fn raw(&self) -> *mut AVFrame {
        self.ptr
    }

    pub fn width(&self) -> i32 {
        unsafe { (*self.ptr).width }
    }

    pub fn height(&self) -> i32 {
        unsafe { (*self.ptr).height }
    }

    pub fn format(&self) -> i32 {
        unsafe { (*self.ptr).format }
    }

    pub fn pts(&self) -> i64 {
        unsafe { (*self.ptr).pts }
    }
}

impl Drop for OwnedFrame {
    fn drop(&mut self) {
        unsafe { (self.api.av_frame_free)(&mut self.ptr) };
    }
}

fn stream_at(ctx: *mut AVFormatContext, index: i32) -> *mut AVStream {
    unsafe {
        let streams = std::slice::from_raw_parts((*ctx).streams, (*ctx).nb_streams as usize);
        streams[index as usize]
    }
}

pub fn time_to_seconds(pts: i64, start_time: i64, tb: AVRational) -> Option<f64> {
    if pts == AV_NOPTS_VALUE {
        return None;
    }
    let base = if start_time == AV_NOPTS_VALUE {
        0
    } else {
        start_time
    };
    Some((pts - base) as f64 * tb.to_f64())
}

fn codec_name(api: &Api, codec_id: i32) -> String {
    let p = unsafe { (api.avcodec_get_name)(codec_id) };
    if p.is_null() {
        "?".to_string()
    } else {
        unsafe { std::ffi::CStr::from_ptr(p) }
            .to_string_lossy()
            .into_owned()
    }
}

pub struct VideoDecoder {
    api: Arc<Api>,
    ctx: *mut AVCodecContext,
    pub stream_index: i32,
    pub time_base: AVRational,
    pub start_time: i64,
    pub fps: f64,
    pub width: i32,
    pub height: i32,
    pub codec: String,
    /// После перемотки кадры с PTS раньше этой позиции (секунды) отбрасываются.
    skip_before: Option<f64>,
}

impl VideoDecoder {
    fn open(
        api: Arc<Api>,
        ctx_fmt: *mut AVFormatContext,
        stream_index: i32,
        codec: *const AVCodec,
    ) -> Result<VideoDecoder, String> {
        let stream = stream_at(ctx_fmt, stream_index);
        let par = unsafe { &*(*stream).codecpar };

        let ctx = unsafe { (api.avcodec_alloc_context3)(codec) };
        if ctx.is_null() {
            return Err("avcodec_alloc_context3 вернул NULL".into());
        }
        let ret = unsafe { (api.avcodec_parameters_to_context)(ctx, (*stream).codecpar) };
        if ret < 0 {
            let mut ctx = ctx;
            unsafe { (api.avcodec_free_context)(&mut ctx) };
            return Err(format!(
                "не удалось перенести параметры видео: {}",
                api.err_str(ret)
            ));
        }
        // Авто-потоки: программное декодирование идёт в несколько ядер — быстрее
        // и ровнее, особенно при досчёте от ключевого кадра после перемотки.
        let threads = CString::new("threads").map_err(|_| "имя опции".to_string())?;
        let _ =
            unsafe { (api.av_opt_set_int)(ctx as *mut std::ffi::c_void, threads.as_ptr(), 0, 0) };
        let ret = unsafe { (api.avcodec_open2)(ctx, codec, std::ptr::null_mut()) };
        if ret < 0 {
            let mut ctx = ctx;
            unsafe { (api.avcodec_free_context)(&mut ctx) };
            return Err(format!(
                "не удалось открыть видео-декодер: {}",
                api.err_str(ret)
            ));
        }

        let fr = unsafe { (api.av_guess_frame_rate)(ctx_fmt, stream, std::ptr::null_mut()) };
        let mut fps = fr.to_f64();
        if !(fps.is_finite() && fps > 0.1) {
            fps = 25.0;
        }

        Ok(VideoDecoder {
            codec: codec_name(&api, par.codec_id),
            api,
            ctx,
            stream_index,
            time_base: unsafe { (*stream).time_base },
            start_time: unsafe { (*stream).start_time },
            fps,
            width: par.width,
            height: par.height,
            skip_before: None,
        })
    }

    fn send(&mut self, pkt: *const AVPacket) -> Result<(), String> {
        let ret = unsafe { (self.api.avcodec_send_packet)(self.ctx, pkt) };
        if ret < 0 && ret != AVERROR_EAGAIN && ret != AVERROR_EOF {
            return Err(format!(
                "ошибка отправки пакета видео: {}",
                self.api.err_str(ret)
            ));
        }
        Ok(())
    }

    fn drain(&mut self, queue: &mut VecDeque<OwnedFrame>) -> Result<(), String> {
        loop {
            let mut frame = unsafe { (self.api.av_frame_alloc)() };
            if frame.is_null() {
                return Err("av_frame_alloc вернул NULL".into());
            }
            let ret = unsafe { (self.api.avcodec_receive_frame)(self.ctx, frame) };
            if ret < 0 {
                unsafe { (self.api.av_frame_free)(&mut frame) };
                if ret == AVERROR_EAGAIN || ret == AVERROR_EOF {
                    return Ok(());
                }
                return Err(format!("ошибка получения кадра: {}", self.api.err_str(ret)));
            }
            if let Some(min) = self.skip_before {
                let pts = unsafe { (*frame).pts };
                match time_to_seconds(pts, self.start_time, self.time_base) {
                    Some(t) if t + 1e-6 < min => {
                        unsafe { (self.api.av_frame_free)(&mut frame) };
                        continue;
                    }
                    _ => self.skip_before = None,
                }
            }
            queue.push_back(OwnedFrame::new(self.api.clone(), frame));
        }
    }

    fn flush(&mut self) {
        unsafe { (self.api.avcodec_flush_buffers)(self.ctx) };
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        unsafe { (self.api.avcodec_free_context)(&mut self.ctx) };
    }
}

pub struct AudioDecoder {
    api: Arc<Api>,
    ctx: *mut AVCodecContext,
    swr: *mut SwrContext,
    pub stream_index: i32,
    pub sample_rate: i32,
    pub channels: i32,
    pub codec: String,
    time_base: AVRational,
    start_time: i64,
    /// После перемотки кадры с PTS раньше этой позиции (секунды) отбрасываются.
    skip_before: Option<f64>,
}

impl AudioDecoder {
    fn open(
        api: Arc<Api>,
        ctx_fmt: *mut AVFormatContext,
        stream_index: i32,
        codec: *const AVCodec,
        out_rate: u32,
    ) -> Result<AudioDecoder, String> {
        let stream = stream_at(ctx_fmt, stream_index);
        let par = unsafe { &*(*stream).codecpar };

        let ctx = unsafe { (api.avcodec_alloc_context3)(codec) };
        if ctx.is_null() {
            return Err("avcodec_alloc_context3 вернул NULL".into());
        }
        let ret = unsafe { (api.avcodec_parameters_to_context)(ctx, (*stream).codecpar) };
        if ret < 0 {
            let mut ctx = ctx;
            unsafe { (api.avcodec_free_context)(&mut ctx) };
            return Err(format!(
                "не удалось перенести параметры аудио: {}",
                api.err_str(ret)
            ));
        }
        let ret = unsafe { (api.avcodec_open2)(ctx, codec, std::ptr::null_mut()) };
        if ret < 0 {
            let mut ctx = ctx;
            unsafe { (api.avcodec_free_context)(&mut ctx) };
            return Err(format!(
                "не удалось открыть аудио-декодер: {}",
                api.err_str(ret)
            ));
        }

        // Входная раскладка каналов: из codecpar, при отсутствии — стерео по умолчанию.
        let mut in_layout = par.ch_layout;
        if in_layout.order == AV_CHANNEL_ORDER_UNSPEC || in_layout.nb_channels <= 0 {
            unsafe { (api.av_channel_layout_default)(&mut in_layout, 2) };
        }
        let mut out_layout = AVChannelLayout::default();
        unsafe { (api.av_channel_layout_default)(&mut out_layout, 2) };

        let mut swr: *mut SwrContext = std::ptr::null_mut();
        let ret = unsafe {
            (api.swr_alloc_set_opts2)(
                &mut swr,
                &out_layout,
                AV_SAMPLE_FMT_FLT,
                out_rate as i32,
                &in_layout,
                par.format,
                par.sample_rate,
                0,
                std::ptr::null_mut(),
            )
        };
        if ret < 0 || swr.is_null() {
            let mut ctx = ctx;
            unsafe { (api.avcodec_free_context)(&mut ctx) };
            return Err(format!(
                "не удалось создать ресемплер: {}",
                api.err_str(ret)
            ));
        }
        let ret = unsafe { (api.swr_init)(swr) };
        if ret < 0 {
            unsafe { (api.swr_free)(&mut swr) };
            let mut ctx = ctx;
            unsafe { (api.avcodec_free_context)(&mut ctx) };
            return Err(format!("swr_init: {}", api.err_str(ret)));
        }

        Ok(AudioDecoder {
            codec: codec_name(&api, par.codec_id),
            api,
            ctx,
            swr,
            stream_index,
            sample_rate: par.sample_rate,
            channels: in_layout.nb_channels,
            time_base: unsafe { (*stream).time_base },
            start_time: unsafe { (*stream).start_time },
            skip_before: None,
        })
    }

    fn send(&mut self, pkt: *const AVPacket) -> Result<(), String> {
        let ret = unsafe { (self.api.avcodec_send_packet)(self.ctx, pkt) };
        if ret < 0 && ret != AVERROR_EAGAIN && ret != AVERROR_EOF {
            return Err(format!(
                "ошибка отправки пакета аудио: {}",
                self.api.err_str(ret)
            ));
        }
        Ok(())
    }

    fn drain(&mut self, mut sink: Option<&mut AudioOut>) -> Result<(), String> {
        let mut out: Vec<f32> = Vec::new();
        loop {
            let mut frame = unsafe { (self.api.av_frame_alloc)() };
            if frame.is_null() {
                return Err("av_frame_alloc вернул NULL".into());
            }
            let ret = unsafe { (self.api.avcodec_receive_frame)(self.ctx, frame) };
            if ret < 0 {
                unsafe { (self.api.av_frame_free)(&mut frame) };
                if ret == AVERROR_EAGAIN || ret == AVERROR_EOF {
                    break;
                }
                return Err(format!(
                    "ошибка получения аудиокадра: {}",
                    self.api.err_str(ret)
                ));
            }
            if let Some(min) = self.skip_before {
                let pts = unsafe { (*frame).pts };
                match time_to_seconds(pts, self.start_time, self.time_base) {
                    Some(t) if t + 1e-6 < min => {
                        unsafe { (self.api.av_frame_free)(&mut frame) };
                        continue;
                    }
                    _ => self.skip_before = None,
                }
            }

            let nb = unsafe { (*frame).nb_samples };
            if nb > 0 && sink.is_some() {
                let capacity = unsafe { (self.api.swr_get_out_samples)(self.swr, nb) }.max(nb) + 32;
                out.resize(capacity as usize * 2, 0.0);
                let mut out_ptrs: [*mut u8; 8] = [std::ptr::null_mut(); 8];
                out_ptrs[0] = out.as_mut_ptr() as *mut u8;
                let in_ptrs = unsafe { (*frame).extended_data as *const *const u8 };
                let converted = unsafe {
                    (self.api.swr_convert)(self.swr, out_ptrs.as_mut_ptr(), capacity, in_ptrs, nb)
                };
                if converted > 0 {
                    if let Some(s) = sink.as_deref_mut() {
                        s.push(&out[..converted as usize * 2]);
                    }
                }
            }
            unsafe { (self.api.av_frame_free)(&mut frame) };
        }
        Ok(())
    }

    fn flush(&mut self) {
        unsafe { (self.api.avcodec_flush_buffers)(self.ctx) };
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        unsafe {
            (self.api.swr_free)(&mut self.swr);
            (self.api.avcodec_free_context)(&mut self.ctx);
        }
    }
}

pub enum Pump {
    Filled,
    Eof,
}

pub struct PumpLimits {
    pub max_video: usize,
    pub audio_high_water: f64,
    /// Ограничение времени на один вызов `pump` (`None` — без ограничения).
    pub time_budget: Option<Duration>,
}

pub struct Demuxer {
    api: Arc<Api>,
    ctx: *mut AVFormatContext,
    pkt: *mut AVPacket,
    pub video: Option<VideoDecoder>,
    pub audio: Option<AudioDecoder>,
    pub duration: f64,
    pub eof: bool,
}

impl Demuxer {
    pub fn open(api: Arc<Api>, path: &Path, out_rate: u32) -> Result<Demuxer, String> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| "недопустимый путь к файлу".to_string())?;
        let mut ctx: *mut AVFormatContext = std::ptr::null_mut();
        let ret = unsafe {
            (api.avformat_open_input)(
                &mut ctx,
                cpath.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        if ret < 0 || ctx.is_null() {
            return Err(format!(
                "не удалось открыть «{}»: {}",
                path.display(),
                api.err_str(ret)
            ));
        }
        let ret = unsafe { (api.avformat_find_stream_info)(ctx, std::ptr::null_mut()) };
        if ret < 0 {
            let mut ctx = ctx;
            unsafe { (api.avformat_close_input)(&mut ctx) };
            return Err(format!(
                "не удалось прочитать заголовки: {}",
                api.err_str(ret)
            ));
        }

        let mut video = None;
        let mut audio = None;

        let mut codec: *const AVCodec = std::ptr::null();
        let vi =
            unsafe { (api.av_find_best_stream)(ctx, AVMEDIA_TYPE_VIDEO, -1, -1, &mut codec, 0) };
        if vi >= 0 && !codec.is_null() {
            match VideoDecoder::open(api.clone(), ctx, vi, codec) {
                Ok(dec) => video = Some(dec),
                Err(e) => {
                    // Иначе контекст формата и открытый файл утекали при ошибке.
                    let mut ctx = ctx;
                    unsafe { (api.avformat_close_input)(&mut ctx) };
                    return Err(e);
                }
            }
        }

        let mut acodec: *const AVCodec = std::ptr::null();
        let ai =
            unsafe { (api.av_find_best_stream)(ctx, AVMEDIA_TYPE_AUDIO, -1, -1, &mut acodec, 0) };
        if ai >= 0 && !acodec.is_null() {
            match AudioDecoder::open(api.clone(), ctx, ai, acodec, out_rate) {
                Ok(dec) => audio = Some(dec),
                Err(e) => crate::log::warn(&format!("аудиодорожка пропущена: {e}")),
            }
        }

        if video.is_none() && audio.is_none() {
            let mut ctx = ctx;
            unsafe { (api.avformat_close_input)(&mut ctx) };
            return Err("в файле нет видео- или аудиодорожек".into());
        }

        let duration = unsafe {
            let d = (*ctx).duration;
            if d > 0 {
                d as f64 / AV_TIME_BASE as f64
            } else {
                let streams =
                    std::slice::from_raw_parts((*ctx).streams, (*ctx).nb_streams as usize);
                streams
                    .iter()
                    .filter_map(|s| {
                        let s = &**s;
                        if s.duration > 0 {
                            Some(s.duration as f64 * s.time_base.to_f64())
                        } else {
                            None
                        }
                    })
                    .fold(0.0f64, f64::max)
            }
        };

        let pkt = unsafe { (api.av_packet_alloc)() };
        if pkt.is_null() {
            let mut ctx = ctx;
            unsafe { (api.avformat_close_input)(&mut ctx) };
            return Err("av_packet_alloc вернул NULL".into());
        }

        Ok(Demuxer {
            api,
            ctx,
            pkt,
            video,
            audio,
            duration,
            eof: false,
        })
    }

    /// Подаёт пакеты в декодеры до заполнения очередей. Eof — конец файла.
    pub fn pump(
        &mut self,
        mut sink: Option<&mut AudioOut>,
        video_q: &mut VecDeque<OwnedFrame>,
        limits: &PumpLimits,
    ) -> Result<Pump, String> {
        if self.eof {
            return Ok(Pump::Eof);
        }
        let started = Instant::now();

        for _ in 0..1024 {
            let over_budget = limits
                .time_budget
                .map(|budget| started.elapsed() >= budget)
                .unwrap_or(false);
            if over_budget {
                return Ok(Pump::Filled);
            }
            if let Some(v) = &mut self.video {
                v.drain(video_q)?;
            }
            if let Some(a) = &mut self.audio {
                a.drain(sink.as_deref_mut())?;
            }

            let video_active = self.video.is_some();
            let audio_active = self.audio.is_some() && sink.is_some();
            let video_ready = !video_active || video_q.len() >= limits.max_video;
            let audio_ready = !audio_active
                || sink.as_deref().map(|s| s.buffered_secs()).unwrap_or(0.0)
                    >= limits.audio_high_water;
            // Если потребителей нет (проверка файла без звукового устройства),
            // читаем до конца, иначе вызов завершится, не прочитав ни одного пакета.
            let no_consumers = !video_active && !audio_active;
            if video_ready && audio_ready && !no_consumers {
                return Ok(Pump::Filled);
            }

            let ret = unsafe { (self.api.av_read_frame)(self.ctx, self.pkt) };
            if ret < 0 {
                self.eof = true;
                if let Some(v) = &mut self.video {
                    v.send(std::ptr::null())?;
                    v.drain(video_q)?;
                }
                if let Some(a) = &mut self.audio {
                    a.send(std::ptr::null())?;
                    a.drain(sink.as_deref_mut())?;
                }
                return Ok(Pump::Eof);
            }

            let idx = unsafe { (*self.pkt).stream_index };
            let mut handled = false;
            let mut send_result: Result<(), String> = Ok(());
            if let Some(v) = &mut self.video {
                if v.stream_index == idx {
                    send_result = v.send(self.pkt);
                    handled = true;
                }
            }
            if !handled {
                if let Some(a) = &mut self.audio {
                    if a.stream_index == idx {
                        send_result = a.send(self.pkt);
                    }
                }
            }
            // Пакет освобождаем в любом случае, иначе при ошибке декодера
            // утекал бы буфер пакета.
            unsafe { (self.api.av_packet_unref)(self.pkt) };
            send_result?;
        }
        Ok(Pump::Filled)
    }

    pub fn seek(&mut self, pos: f64) -> Result<(), String> {
        let target = pos.max(0.0);
        let ts = (target * AV_TIME_BASE as f64) as i64;
        let ret = unsafe {
            (self.api.avformat_seek_file)(
                self.ctx,
                -1,
                i64::MIN,
                ts,
                i64::MAX,
                AVSEEK_FLAG_BACKWARD,
            )
        };
        if ret < 0 {
            return Err(format!("ошибка перемотки: {}", self.api.err_str(ret)));
        }
        if let Some(v) = &mut self.video {
            v.flush();
            v.skip_before = Some(target);
        }
        if let Some(a) = &mut self.audio {
            a.flush();
            a.skip_before = Some(target);
        }
        self.eof = false;
        Ok(())
    }

    pub fn video_pts(&self, frame: &OwnedFrame) -> Option<f64> {
        match &self.video {
            Some(v) => time_to_seconds(frame.pts(), v.start_time, v.time_base),
            None => None,
        }
    }

    pub fn info_line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(v) = &self.video {
            parts.push(format!(
                "видео {} {}x{} {:.3} fps",
                v.codec, v.width, v.height, v.fps
            ));
        }
        if let Some(a) = &self.audio {
            parts.push(format!(
                "аудио {} {} Гц, {} канала",
                a.codec, a.sample_rate, a.channels
            ));
        }
        parts.join("; ")
    }
}

impl Drop for Demuxer {
    fn drop(&mut self) {
        unsafe {
            if !self.pkt.is_null() {
                (self.api.av_packet_free)(&mut self.pkt);
            }
            if !self.ctx.is_null() {
                (self.api.avformat_close_input)(&mut self.ctx);
            }
        }
    }
}
