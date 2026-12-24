//! Динамические привязки к FFmpeg (avutil, avcodec, avformat, swscale, swresample).
//!
//! Плеер не требует FFmpeg SDK на этапе сборки: библиотеки загружаются во время
//! выполнения из папки рядом с exe, из `deps\ffmpeg\bin` или из PATH.
//! Смещения полей структур сняты с реальных заголовков FFmpeg 8.1
//! (`win64-lgpl-shared` и `win32-lgpl-shared`) компилятором MSVC через
//! `offsetof` отдельно для x64 и x86 — раскладка зависит от размера указателей.
//! Поэтому обращения к чужим структурам опираются на проверенную раскладку,
//! а не на догадку. Мажорная версия проверяется при загрузке.

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::{Path, PathBuf};

use libloading::Library;

// --- константы (значения сняты с заголовков FFmpeg 8.1) ---
pub const AV_NOPTS_VALUE: i64 = i64::MIN;
pub const AVERROR_EOF: i32 = -541_478_725;
pub const AVERROR_EAGAIN: i32 = -11;
pub const AV_TIME_BASE: i64 = 1_000_000;
pub const AVSEEK_FLAG_BACKWARD: i32 = 1;
pub const AV_LOG_ERROR: i32 = 16;
pub const AV_LOG_QUIET: i32 = -8;

pub const AVMEDIA_TYPE_VIDEO: i32 = 0;
pub const AVMEDIA_TYPE_AUDIO: i32 = 1;

pub const AV_PIX_FMT_BGRA: i32 = 28;
pub const AV_SAMPLE_FMT_FLT: i32 = 3;
pub const AV_CHANNEL_ORDER_UNSPEC: i32 = 0;
pub const SWS_BILINEAR: i32 = 2;
pub const SWS_BICUBIC: i32 = 4;

pub const EXPECTED_AVCODEC_MAJOR: u32 = 62;
pub const EXPECTED_AVFORMAT_MAJOR: u32 = 62;
pub const EXPECTED_AVUTIL_MAJOR: u32 = 60;
pub const EXPECTED_SWSCALE_MAJOR: u32 = 9;
pub const EXPECTED_SWRESAMPLE_MAJOR: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AVRational {
    pub num: i32,
    pub den: i32,
}

impl AVRational {
    pub fn to_f64(self) -> f64 {
        if self.den == 0 {
            0.0
        } else {
            self.num as f64 / self.den as f64
        }
    }
}

// align(8) нужен для x86: в MSVC размер AVChannelLayout равен 24 (u64 идёт
// по смещению 8, хвост дополняется до 8 байт), на x64 выравнивание и так 8.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct AVChannelLayout {
    pub order: i32,
    pub nb_channels: i32,
    pub u: u64,
    pub opaque: *mut c_void,
}

impl Default for AVChannelLayout {
    fn default() -> Self {
        AVChannelLayout {
            order: 0,
            nb_channels: 0,
            u: 0,
            opaque: std::ptr::null_mut(),
        }
    }
}

/// Только читаемые поля; смещения сняты с FFmpeg 8.1 (sizeof x64 = 480, x86 = 368).
#[cfg(target_pointer_width = "64")]
#[repr(C)]
pub struct AVFormatContext {
    _pad0: [u8; 44],
    pub nb_streams: u32,
    pub streams: *mut *mut AVStream,
    _pad1: [u8; 40],
    pub start_time: i64,
    pub duration: i64,
}

/// x86-раскладка: указатели 4 байта, смещения сняты MSVC (`offsetof`).
#[cfg(target_pointer_width = "32")]
#[repr(C)]
pub struct AVFormatContext {
    _pad0: [u8; 24],
    pub nb_streams: u32,
    pub streams: *mut *mut AVStream,
    _pad1: [u8; 24],
    pub start_time: i64,
    pub duration: i64,
}

/// FFmpeg 8.1: sizeof x64 = 216, x86 = 184.
#[cfg(target_pointer_width = "64")]
#[repr(C)]
pub struct AVStream {
    _pad0: [u8; 8],
    pub index: i32,
    pub id: i32,
    pub codecpar: *mut AVCodecParameters,
    _pad1: [u8; 8],
    pub time_base: AVRational,
    pub start_time: i64,
    pub duration: i64,
    pub nb_frames: i64,
    pub disposition: i32,
}

/// x86-раскладка: sizeof = 184.
#[cfg(target_pointer_width = "32")]
#[repr(C)]
pub struct AVStream {
    _pad0: [u8; 4],
    pub index: i32,
    pub id: i32,
    pub codecpar: *mut AVCodecParameters,
    _pad1: [u8; 4],
    pub time_base: AVRational,
    _pad2: [u8; 4],
    pub start_time: i64,
    pub duration: i64,
    pub nb_frames: i64,
    pub disposition: i32,
}

/// FFmpeg 8.1: sizeof x64 = 184, x86 = 168.
#[cfg(target_pointer_width = "64")]
#[repr(C)]
pub struct AVCodecParameters {
    pub codec_type: i32,
    pub codec_id: i32,
    _pad0: [u8; 36],
    pub format: i32,
    _pad1: [u8; 16],
    pub profile: i32,
    pub level: i32,
    pub width: i32,
    pub height: i32,
    _pad2: [u8; 48],
    pub ch_layout: AVChannelLayout,
    pub sample_rate: i32,
    _pad3: [u8; 28],
}

/// x86-раскладка: sizeof = 168.
#[cfg(target_pointer_width = "32")]
#[repr(C)]
pub struct AVCodecParameters {
    pub codec_type: i32,
    pub codec_id: i32,
    _pad0: [u8; 20],
    pub format: i32,
    _pad1: [u8; 16],
    pub profile: i32,
    pub level: i32,
    pub width: i32,
    pub height: i32,
    _pad2: [u8; 48],
    pub ch_layout: AVChannelLayout,
    pub sample_rate: i32,
    _pad3: [u8; 28],
}

/// Читаемые поля кадра; FFmpeg 8.1: sizeof x64 = 424, x86 = 296.
#[cfg(target_pointer_width = "64")]
#[repr(C)]
pub struct AVFrame {
    pub data: [*mut u8; 8],
    pub linesize: [i32; 8],
    pub extended_data: *mut *mut u8,
    pub width: i32,
    pub height: i32,
    pub nb_samples: i32,
    pub format: i32,
    _pad0: [u8; 16],
    pub pts: i64,
    pub pkt_dts: i64,
    _pad1: [u8; 28],
    pub sample_rate: i32,
}

/// x86-раскладка: sizeof = 296.
#[cfg(target_pointer_width = "32")]
#[repr(C)]
pub struct AVFrame {
    pub data: [*mut u8; 8],
    pub linesize: [i32; 8],
    pub extended_data: *mut *mut u8,
    pub width: i32,
    pub height: i32,
    pub nb_samples: i32,
    pub format: i32,
    _pad0: [u8; 12],
    pub pts: i64,
    pub pkt_dts: i64,
    _pad1: [u8; 20],
    pub sample_rate: i32,
}

/// FFmpeg 8.1: sizeof x64 = 104, x86 = 80.
#[cfg(target_pointer_width = "64")]
#[repr(C)]
pub struct AVPacket {
    _pad0: [u8; 8],
    pub pts: i64,
    pub dts: i64,
    pub data: *mut u8,
    pub size: i32,
    pub stream_index: i32,
    pub flags: i32,
    _pad1: [u8; 20],
    pub duration: i64,
    pub pos: i64,
}

/// x86-раскладка: sizeof = 80.
#[cfg(target_pointer_width = "32")]
#[repr(C)]
pub struct AVPacket {
    _pad0: [u8; 8],
    pub pts: i64,
    pub dts: i64,
    pub data: *mut u8,
    pub size: i32,
    pub stream_index: i32,
    pub flags: i32,
    _pad1: [u8; 8],
    pub duration: i64,
    pub pos: i64,
}

#[repr(C)]
pub struct AVCodec {
    _private: [u8; 0],
}
#[repr(C)]
pub struct AVCodecContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct SwsContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct SwrContext {
    _private: [u8; 0],
}

type SlicePtr = *const *const u8;

pub struct Api {
    _libs: Vec<Library>,

    pub avutil_version: unsafe extern "C" fn() -> u32,
    pub av_frame_alloc: unsafe extern "C" fn() -> *mut AVFrame,
    pub av_frame_free: unsafe extern "C" fn(*mut *mut AVFrame),
    pub av_frame_clone: unsafe extern "C" fn(*const AVFrame) -> *mut AVFrame,
    pub av_frame_unref: unsafe extern "C" fn(*mut AVFrame),
    pub av_packet_alloc: unsafe extern "C" fn() -> *mut AVPacket,
    pub av_packet_free: unsafe extern "C" fn(*mut *mut AVPacket),
    pub av_packet_unref: unsafe extern "C" fn(*mut AVPacket),
    pub av_strerror: unsafe extern "C" fn(c_int, *mut c_char, usize) -> c_int,
    pub av_log_set_level: unsafe extern "C" fn(c_int),
    pub av_opt_set_int: unsafe extern "C" fn(*mut c_void, *const c_char, i64, c_int) -> c_int,
    pub av_channel_layout_default: unsafe extern "C" fn(*mut AVChannelLayout, c_int),
    pub av_channel_layout_describe:
        unsafe extern "C" fn(*const AVChannelLayout, *mut c_char, usize) -> c_int,

    pub avcodec_version: unsafe extern "C" fn() -> u32,
    pub avcodec_find_decoder: unsafe extern "C" fn(c_int) -> *const AVCodec,
    pub avcodec_alloc_context3: unsafe extern "C" fn(*const AVCodec) -> *mut AVCodecContext,
    pub avcodec_free_context: unsafe extern "C" fn(*mut *mut AVCodecContext),
    pub avcodec_parameters_to_context:
        unsafe extern "C" fn(*mut AVCodecContext, *const AVCodecParameters) -> c_int,
    pub avcodec_open2:
        unsafe extern "C" fn(*mut AVCodecContext, *const AVCodec, *mut *mut c_void) -> c_int,
    pub avcodec_send_packet: unsafe extern "C" fn(*mut AVCodecContext, *const AVPacket) -> c_int,
    pub avcodec_receive_frame: unsafe extern "C" fn(*mut AVCodecContext, *mut AVFrame) -> c_int,
    pub avcodec_flush_buffers: unsafe extern "C" fn(*mut AVCodecContext),
    pub avcodec_get_name: unsafe extern "C" fn(c_int) -> *const c_char,

    pub avformat_version: unsafe extern "C" fn() -> u32,
    pub avformat_open_input: unsafe extern "C" fn(
        *mut *mut AVFormatContext,
        *const c_char,
        *const c_void,
        *mut *mut c_void,
    ) -> c_int,
    pub avformat_find_stream_info:
        unsafe extern "C" fn(*mut AVFormatContext, *mut *mut c_void) -> c_int,
    pub avformat_close_input: unsafe extern "C" fn(*mut *mut AVFormatContext),
    pub av_find_best_stream: unsafe extern "C" fn(
        *mut AVFormatContext,
        c_int,
        c_int,
        c_int,
        *mut *const AVCodec,
        c_int,
    ) -> c_int,
    pub av_read_frame: unsafe extern "C" fn(*mut AVFormatContext, *mut AVPacket) -> c_int,
    pub avformat_seek_file:
        unsafe extern "C" fn(*mut AVFormatContext, c_int, i64, i64, i64, c_int) -> c_int,
    pub av_guess_frame_rate:
        unsafe extern "C" fn(*mut AVFormatContext, *mut AVStream, *mut AVFrame) -> AVRational,

    pub swscale_version: unsafe extern "C" fn() -> u32,
    pub sws_getContext: unsafe extern "C" fn(
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        *mut c_void,
        *mut c_void,
        *const f64,
    ) -> *mut SwsContext,
    pub sws_scale: unsafe extern "C" fn(
        *mut SwsContext,
        SlicePtr,
        *const c_int,
        c_int,
        c_int,
        *const *mut u8,
        *const c_int,
    ) -> c_int,
    pub sws_freeContext: unsafe extern "C" fn(*mut SwsContext),

    pub swresample_version: unsafe extern "C" fn() -> u32,
    pub swr_alloc: unsafe extern "C" fn() -> *mut SwrContext,
    pub swr_alloc_set_opts2: unsafe extern "C" fn(
        *mut *mut SwrContext,
        *const AVChannelLayout,
        c_int,
        c_int,
        *const AVChannelLayout,
        c_int,
        c_int,
        c_int,
        *mut c_void,
    ) -> c_int,
    pub swr_init: unsafe extern "C" fn(*mut SwrContext) -> c_int,
    pub swr_convert:
        unsafe extern "C" fn(*mut SwrContext, *mut *mut u8, c_int, SlicePtr, c_int) -> c_int,
    pub swr_get_out_samples: unsafe extern "C" fn(*mut SwrContext, c_int) -> c_int,
    pub swr_free: unsafe extern "C" fn(*mut *mut SwrContext),
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {{
        unsafe { $lib.get(concat!($name, "\0").as_bytes()) }
            .map(|s| *s)
            .map_err(|e| format!("символ {}: {e}", $name))
    }};
}

fn candidates(name: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
            dirs.push(dir.join("deps").join("ffmpeg").join("bin"));
            dirs.push(dir.join("ffmpeg").join("bin"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.clone());
        dirs.push(cwd.join("deps").join("ffmpeg").join("bin"));
        if cfg!(target_arch = "x86") {
            dirs.push(cwd.join("deps").join("ffmpeg-x86").join("bin"));
        }
    }
    let mut out: Vec<PathBuf> = dirs.iter().map(|d| d.join(format!("{name}.dll"))).collect();
    out.push(PathBuf::from(format!("{name}.dll")));
    out
}

fn open_lib(name: &str) -> Result<Library, String> {
    let mut errors = Vec::new();
    for path in candidates(name) {
        match unsafe { Library::new(Path::new(&path)) } {
            Ok(lib) => return Ok(lib),
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    Err(format!(
        "не найдена библиотека {name}.dll. Положите DLL FFmpeg рядом с exe \
         (или в deps\\ffmpeg\\bin). Проверенные пути: {}",
        errors.join("; ")
    ))
}

impl Api {
    pub fn load() -> Result<Api, String> {
        let lib_avutil = open_lib("avutil-60")?;
        let lib_avcodec = open_lib("avcodec-62")?;
        let lib_avformat = open_lib("avformat-62")?;
        let lib_swscale = open_lib("swscale-9")?;
        let lib_swresample = open_lib("swresample-6")?;

        let avutil_version = sym!(lib_avutil, "avutil_version")?;
        let av_frame_alloc = sym!(lib_avutil, "av_frame_alloc")?;
        let av_frame_free = sym!(lib_avutil, "av_frame_free")?;
        let av_frame_clone = sym!(lib_avutil, "av_frame_clone")?;
        let av_frame_unref = sym!(lib_avutil, "av_frame_unref")?;
        let av_packet_alloc = sym!(lib_avcodec, "av_packet_alloc")?;
        let av_packet_free = sym!(lib_avcodec, "av_packet_free")?;
        let av_packet_unref = sym!(lib_avcodec, "av_packet_unref")?;
        let av_strerror = sym!(lib_avutil, "av_strerror")?;
        let av_log_set_level = sym!(lib_avutil, "av_log_set_level")?;
        let av_opt_set_int = sym!(lib_avutil, "av_opt_set_int")?;
        let av_channel_layout_default = sym!(lib_avutil, "av_channel_layout_default")?;
        let av_channel_layout_describe = sym!(lib_avutil, "av_channel_layout_describe")?;

        let avcodec_version = sym!(lib_avcodec, "avcodec_version")?;
        let avcodec_find_decoder = sym!(lib_avcodec, "avcodec_find_decoder")?;
        let avcodec_alloc_context3 = sym!(lib_avcodec, "avcodec_alloc_context3")?;
        let avcodec_free_context = sym!(lib_avcodec, "avcodec_free_context")?;
        let avcodec_parameters_to_context = sym!(lib_avcodec, "avcodec_parameters_to_context")?;
        let avcodec_open2 = sym!(lib_avcodec, "avcodec_open2")?;
        let avcodec_send_packet = sym!(lib_avcodec, "avcodec_send_packet")?;
        let avcodec_receive_frame = sym!(lib_avcodec, "avcodec_receive_frame")?;
        let avcodec_flush_buffers = sym!(lib_avcodec, "avcodec_flush_buffers")?;
        let avcodec_get_name = sym!(lib_avcodec, "avcodec_get_name")?;

        let avformat_version = sym!(lib_avformat, "avformat_version")?;
        let avformat_open_input = sym!(lib_avformat, "avformat_open_input")?;
        let avformat_find_stream_info = sym!(lib_avformat, "avformat_find_stream_info")?;
        let avformat_close_input = sym!(lib_avformat, "avformat_close_input")?;
        let av_find_best_stream = sym!(lib_avformat, "av_find_best_stream")?;
        let av_read_frame = sym!(lib_avformat, "av_read_frame")?;
        let avformat_seek_file = sym!(lib_avformat, "avformat_seek_file")?;
        let av_guess_frame_rate = sym!(lib_avformat, "av_guess_frame_rate")?;

        let swscale_version = sym!(lib_swscale, "swscale_version")?;
        let sws_getContext = sym!(lib_swscale, "sws_getContext")?;
        let sws_scale = sym!(lib_swscale, "sws_scale")?;
        let sws_freeContext = sym!(lib_swscale, "sws_freeContext")?;

        let swresample_version = sym!(lib_swresample, "swresample_version")?;
        let swr_alloc = sym!(lib_swresample, "swr_alloc")?;
        let swr_alloc_set_opts2 = sym!(lib_swresample, "swr_alloc_set_opts2")?;
        let swr_init = sym!(lib_swresample, "swr_init")?;
        let swr_convert = sym!(lib_swresample, "swr_convert")?;
        let swr_get_out_samples = sym!(lib_swresample, "swr_get_out_samples")?;
        let swr_free = sym!(lib_swresample, "swr_free")?;

        let api = Api {
            _libs: vec![
                lib_avutil,
                lib_avcodec,
                lib_avformat,
                lib_swscale,
                lib_swresample,
            ],
            avutil_version,
            av_frame_alloc,
            av_frame_free,
            av_frame_clone,
            av_frame_unref,
            av_packet_alloc,
            av_packet_free,
            av_packet_unref,
            av_strerror,
            av_log_set_level,
            av_opt_set_int,
            av_channel_layout_default,
            av_channel_layout_describe,
            avcodec_version,
            avcodec_find_decoder,
            avcodec_alloc_context3,
            avcodec_free_context,
            avcodec_parameters_to_context,
            avcodec_open2,
            avcodec_send_packet,
            avcodec_receive_frame,
            avcodec_flush_buffers,
            avcodec_get_name,
            avformat_version,
            avformat_open_input,
            avformat_find_stream_info,
            avformat_close_input,
            av_find_best_stream,
            av_read_frame,
            avformat_seek_file,
            av_guess_frame_rate,
            swscale_version,
            sws_getContext,
            sws_scale,
            sws_freeContext,
            swresample_version,
            swr_alloc,
            swr_alloc_set_opts2,
            swr_init,
            swr_convert,
            swr_get_out_samples,
            swr_free,
        };

        api.check_versions()?;
        Ok(api)
    }

    fn major(v: u32) -> u32 {
        v >> 16
    }

    fn check_versions(&self) -> Result<(), String> {
        let avcodec = Self::major(unsafe { (self.avcodec_version)() });
        let avformat = Self::major(unsafe { (self.avformat_version)() });
        let avutil = Self::major(unsafe { (self.avutil_version)() });
        let swscale = Self::major(unsafe { (self.swscale_version)() });
        let swresample = Self::major(unsafe { (self.swresample_version)() });

        let expected = [
            ("libavcodec", avcodec, EXPECTED_AVCODEC_MAJOR),
            ("libavformat", avformat, EXPECTED_AVFORMAT_MAJOR),
            ("libavutil", avutil, EXPECTED_AVUTIL_MAJOR),
            ("libswscale", swscale, EXPECTED_SWSCALE_MAJOR),
            ("libswresample", swresample, EXPECTED_SWRESAMPLE_MAJOR),
        ];
        let wrong: Vec<String> = expected
            .iter()
            .filter(|(_, got, want)| got != want)
            .map(|(name, got, want)| format!("{name}: мажор {got}, ожидался {want}"))
            .collect();
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "несовпадение версий FFmpeg ({}). Плеер собран под FFmpeg 8.x (n8.1, LGPL \
                 shared); замените DLL на комплект из scripts\\fetch-ffmpeg.ps1",
                wrong.join(", ")
            ))
        }
    }

    pub fn version_string(&self) -> String {
        let avutil = unsafe { (self.avutil_version)() };
        format!(
            "FFmpeg {}.{}.{} (avcodec {} / avformat {} / swscale {} / swresample {})",
            Self::major(avutil),
            (avutil >> 8) & 0xff,
            avutil & 0xff,
            Self::major(unsafe { (self.avcodec_version)() }),
            Self::major(unsafe { (self.avformat_version)() }),
            Self::major(unsafe { (self.swscale_version)() }),
            Self::major(unsafe { (self.swresample_version)() }),
        )
    }

    pub fn err_str(&self, code: c_int) -> String {
        let mut buf = [0i8; 256];
        let ret = unsafe { (self.av_strerror)(code, buf.as_mut_ptr() as *mut c_char, buf.len()) };
        if ret < 0 {
            return format!("ошибка FFmpeg {code}");
        }
        unsafe { CStr::from_ptr(buf.as_ptr() as *const c_char) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn set_log_level(&self, level: c_int) {
        unsafe { (self.av_log_set_level)(level) };
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    /// Смещения сняты компилятором MSVC (`offsetof`) с заголовков FFmpeg 8.1
    /// (win64-lgpl-shared и win32-lgpl-shared) — см. комментарий в начале файла.
    #[test]
    fn ffi_layout_matches_headers() {
        assert_eq!(size_of::<AVChannelLayout>(), 24);
        assert_eq!(offset_of!(AVChannelLayout, order), 0);
        assert_eq!(offset_of!(AVChannelLayout, nb_channels), 4);
        assert_eq!(offset_of!(AVChannelLayout, u), 8);
        assert_eq!(offset_of!(AVChannelLayout, opaque), 16);

        assert_eq!(offset_of!(AVPacket, pts), 8);
        assert_eq!(offset_of!(AVPacket, dts), 16);
        assert_eq!(offset_of!(AVPacket, data), 24);
        assert_eq!(
            offset_of!(AVPacket, stream_index),
            if cfg!(target_pointer_width = "64") {
                36
            } else {
                32
            }
        );
        assert_eq!(
            offset_of!(AVPacket, flags),
            if cfg!(target_pointer_width = "64") {
                40
            } else {
                36
            }
        );
        assert_eq!(
            offset_of!(AVPacket, duration),
            if cfg!(target_pointer_width = "64") {
                64
            } else {
                48
            }
        );
        assert_eq!(
            offset_of!(AVPacket, pos),
            if cfg!(target_pointer_width = "64") {
                72
            } else {
                56
            }
        );

        assert_eq!(offset_of!(AVCodecParameters, codec_type), 0);
        assert_eq!(offset_of!(AVCodecParameters, codec_id), 4);
        assert_eq!(
            offset_of!(AVCodecParameters, format),
            if cfg!(target_pointer_width = "64") {
                44
            } else {
                28
            }
        );
        assert_eq!(
            offset_of!(AVCodecParameters, profile),
            if cfg!(target_pointer_width = "64") {
                64
            } else {
                48
            }
        );
        assert_eq!(
            offset_of!(AVCodecParameters, level),
            if cfg!(target_pointer_width = "64") {
                68
            } else {
                52
            }
        );
        assert_eq!(
            offset_of!(AVCodecParameters, width),
            if cfg!(target_pointer_width = "64") {
                72
            } else {
                56
            }
        );
        assert_eq!(
            offset_of!(AVCodecParameters, height),
            if cfg!(target_pointer_width = "64") {
                76
            } else {
                60
            }
        );
        assert_eq!(
            offset_of!(AVCodecParameters, ch_layout),
            if cfg!(target_pointer_width = "64") {
                128
            } else {
                112
            }
        );
        assert_eq!(
            offset_of!(AVCodecParameters, sample_rate),
            if cfg!(target_pointer_width = "64") {
                152
            } else {
                136
            }
        );

        assert_eq!(
            offset_of!(AVStream, index),
            if cfg!(target_pointer_width = "64") {
                8
            } else {
                4
            }
        );
        assert_eq!(
            offset_of!(AVStream, id),
            if cfg!(target_pointer_width = "64") {
                12
            } else {
                8
            }
        );
        assert_eq!(
            offset_of!(AVStream, codecpar),
            if cfg!(target_pointer_width = "64") {
                16
            } else {
                12
            }
        );
        assert_eq!(
            offset_of!(AVStream, time_base),
            if cfg!(target_pointer_width = "64") {
                32
            } else {
                20
            }
        );
        assert_eq!(
            offset_of!(AVStream, start_time),
            if cfg!(target_pointer_width = "64") {
                40
            } else {
                32
            }
        );
        assert_eq!(
            offset_of!(AVStream, duration),
            if cfg!(target_pointer_width = "64") {
                48
            } else {
                40
            }
        );
        assert_eq!(
            offset_of!(AVStream, nb_frames),
            if cfg!(target_pointer_width = "64") {
                56
            } else {
                48
            }
        );
        assert_eq!(
            offset_of!(AVStream, disposition),
            if cfg!(target_pointer_width = "64") {
                64
            } else {
                56
            }
        );

        assert_eq!(
            offset_of!(AVFormatContext, nb_streams),
            if cfg!(target_pointer_width = "64") {
                44
            } else {
                24
            }
        );
        assert_eq!(
            offset_of!(AVFormatContext, streams),
            if cfg!(target_pointer_width = "64") {
                48
            } else {
                28
            }
        );
        assert_eq!(
            offset_of!(AVFormatContext, start_time),
            if cfg!(target_pointer_width = "64") {
                96
            } else {
                56
            }
        );
        assert_eq!(
            offset_of!(AVFormatContext, duration),
            if cfg!(target_pointer_width = "64") {
                104
            } else {
                64
            }
        );

        assert_eq!(offset_of!(AVFrame, data), 0);
        assert_eq!(
            offset_of!(AVFrame, linesize),
            if cfg!(target_pointer_width = "64") {
                64
            } else {
                32
            }
        );
        assert_eq!(
            offset_of!(AVFrame, extended_data),
            if cfg!(target_pointer_width = "64") {
                96
            } else {
                64
            }
        );
        assert_eq!(
            offset_of!(AVFrame, width),
            if cfg!(target_pointer_width = "64") {
                104
            } else {
                68
            }
        );
        assert_eq!(
            offset_of!(AVFrame, height),
            if cfg!(target_pointer_width = "64") {
                108
            } else {
                72
            }
        );
        assert_eq!(
            offset_of!(AVFrame, nb_samples),
            if cfg!(target_pointer_width = "64") {
                112
            } else {
                76
            }
        );
        assert_eq!(
            offset_of!(AVFrame, format),
            if cfg!(target_pointer_width = "64") {
                116
            } else {
                80
            }
        );
        assert_eq!(
            offset_of!(AVFrame, pts),
            if cfg!(target_pointer_width = "64") {
                136
            } else {
                96
            }
        );
        assert_eq!(
            offset_of!(AVFrame, pkt_dts),
            if cfg!(target_pointer_width = "64") {
                144
            } else {
                104
            }
        );
        assert_eq!(
            offset_of!(AVFrame, sample_rate),
            if cfg!(target_pointer_width = "64") {
                180
            } else {
                132
            }
        );
    }
}
