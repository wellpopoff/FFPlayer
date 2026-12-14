//! Отрисовка кадра: swscale конвертирует YUV → BGRA в размер окна с сохранением
//! пропорций (letterbox/pillarbox), результат копируется в буфер softbuffer.

use std::sync::Arc;

use crate::decoder::OwnedFrame;
use crate::ffi::*;

pub struct Renderer {
    api: Arc<Api>,
    sws: *mut SwsContext,
    src_w: i32,
    src_h: i32,
    src_fmt: i32,
    fit_w: i32,
    fit_h: i32,
    bgra: Vec<u32>,
    dst_w: u32,
    dst_h: u32,
    x0: u32,
    y0: u32,
    filter: i32,
    geometry_ready: bool,
}

impl Renderer {
    pub fn new(api: Arc<Api>, filter: i32) -> Renderer {
        Renderer {
            api,
            sws: std::ptr::null_mut(),
            src_w: 0,
            src_h: 0,
            src_fmt: -1,
            fit_w: 0,
            fit_h: 0,
            bgra: Vec::new(),
            dst_w: 0,
            dst_h: 0,
            x0: 0,
            y0: 0,
            filter,
            geometry_ready: false,
        }
    }

    fn free_sws(&mut self) {
        if !self.sws.is_null() {
            unsafe { (self.api.sws_freeContext)(self.sws) };
            self.sws = std::ptr::null_mut();
        }
        self.src_w = 0;
        self.src_h = 0;
        self.src_fmt = -1;
        self.fit_w = 0;
        self.fit_h = 0;
    }

    /// Рисует кадр в `out` (размер ровно win_w*win_h, формат 0x00RRGGBB = байты B,G,R,X).
    pub fn draw(&mut self, frame: &OwnedFrame, win_w: u32, win_h: u32, out: &mut Vec<u32>) {
        let need = (win_w as usize) * (win_h as usize);
        if out.len() != need {
            out.clear();
            out.resize(need, 0);
        }
        let src_w = frame.width();
        let src_h = frame.height();
        let src_fmt = frame.format();
        if src_w <= 0 || src_h <= 0 || win_w == 0 || win_h == 0 {
            return;
        }

        // Вписывание с сохранением пропорций.
        let scale = f64::min(win_w as f64 / src_w as f64, win_h as f64 / src_h as f64);
        let fit_w = ((src_w as f64 * scale).round() as i32).clamp(1, win_w as i32);
        let fit_h = ((src_h as f64 * scale).round() as i32).clamp(1, win_h as i32);
        let geometry_changed = !self.geometry_ready
            || self.dst_w != win_w
            || self.dst_h != win_h
            || self.fit_w != fit_w
            || self.fit_h != fit_h;
        // Контекст swscale привязан и к размеру источника, и к размеру вписанного
        // кадра — при ресайзе окна его нужно пересоздать, иначе кадр поедет.
        let recreate = self.sws.is_null()
            || self.src_w != src_w
            || self.src_h != src_h
            || self.src_fmt != src_fmt
            || self.fit_w != fit_w
            || self.fit_h != fit_h;

        self.dst_w = win_w;
        self.dst_h = win_h;
        self.x0 = ((win_w as i32 - fit_w) / 2).max(0) as u32;
        self.y0 = ((win_h as i32 - fit_h) / 2).max(0) as u32;
        self.geometry_ready = true;

        if geometry_changed {
            // Чёрный фон (letterbox/pillarbox).
            out.fill(0);
        }

        if recreate {
            self.free_sws();
            let sws = unsafe {
                (self.api.sws_getContext)(
                    src_w,
                    src_h,
                    src_fmt,
                    fit_w,
                    fit_h,
                    AV_PIX_FMT_BGRA,
                    self.filter,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            if sws.is_null() {
                crate::log::warn(&format!(
                    "sws_getContext не создан: {src_w}x{src_h} fmt {src_fmt} -> {fit_w}x{fit_h}"
                ));
                return;
            }
            self.sws = sws;
            self.src_w = src_w;
            self.src_h = src_h;
            self.src_fmt = src_fmt;
            self.fit_w = fit_w;
            self.fit_h = fit_h;
        }

        if self.sws.is_null() {
            return;
        }

        if self.bgra.len() != (fit_w as usize) * (fit_h as usize) {
            self.bgra = vec![0u32; (fit_w as usize) * (fit_h as usize)];
        }

        let raw = frame.raw();
        let dst_ptrs: [*mut u8; 4] = [
            self.bgra.as_mut_ptr() as *mut u8,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ];
        let dst_stride: [i32; 4] = [fit_w * 4, 0, 0, 0];
        let scaled = unsafe {
            (self.api.sws_scale)(
                self.sws,
                (*raw).data.as_ptr() as *const *const u8,
                (*raw).linesize.as_ptr(),
                0,
                src_h,
                dst_ptrs.as_ptr(),
                dst_stride.as_ptr(),
            )
        };
        if scaled <= 0 {
            return;
        }

        // Копируем прямоугольник кадра в центр буфера окна.
        let row_len = fit_w as usize;
        let win_w_us = win_w as usize;
        let x0 = self.x0 as usize;
        let y0 = self.y0 as usize;
        for y in 0..fit_h as usize {
            let src_start = y * row_len;
            let dst_start = (y0 + y) * win_w_us + x0;
            out[dst_start..dst_start + row_len]
                .copy_from_slice(&self.bgra[src_start..src_start + row_len]);
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.free_sws();
    }
}
