//! Один экземпляр плеера на пользовательскую сессию.
//!
//! Первая копия берёт именованный мьютекс и поднимает сервер именованного канала.
//! Вторая копия видит мьютекс, отправляет свои аргументы (пути к файлам) в канал
//! и сразу завершается — работающая копия открывает файл и показывает окно.
//! Пустой список путей означает «просто разверни окно».

use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING, PIPE_ACCESS_INBOUND};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

const MUTEX_NAME: &str = "Local\\FFPlayer.SingleInstance.v1";
const PIPE_NAME: &str = "\\\\.\\pipe\\FFPlayer.SingleInstance.v1";

/// Держит мьютекс живым, пока живёт приложение.
pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub enum Launch {
    /// Мы первая копия: в канале будут появляться запросы от следующих запусков.
    Primary {
        guard: Guard,
        incoming: Receiver<Vec<PathBuf>>,
    },
    /// Плеер уже работает; пути отправлены ему.
    Secondary,
}

pub fn acquire(paths: &[PathBuf]) -> Launch {
    let name = wide(MUTEX_NAME);
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle == 0 {
        crate::log::warn("не удалось создать мьютекс единственного экземпляра");
        // Работаем как обычно: лучше два окна, чем ни одного.
        return Launch::Primary {
            guard: Guard(0),
            incoming: start_server(),
        };
    }

    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already_running {
        unsafe { CloseHandle(handle) };
        let forwarded = forward(paths);
        if forwarded {
            crate::log::info("FFPlayer уже запущен: файлы переданы работающей копии");
        } else {
            crate::log::warn("FFPlayer уже запущен, но передать файлы не удалось");
        }
        return Launch::Secondary;
    }

    Launch::Primary {
        guard: Guard(handle),
        incoming: start_server(),
    }
}

fn start_server() -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || server_loop(tx))
        .ok();
    rx
}

fn server_loop(tx: Sender<Vec<PathBuf>>) {
    let name = wide(PIPE_NAME);
    loop {
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                4096,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            crate::log::warn("не удалось создать канал единственного экземпляра");
            return;
        }

        let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) } != 0
            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;

        if !connected {
            unsafe { CloseHandle(pipe) };
            continue;
        }

        // File закрывает дескриптор при drop, поэтому каждый запрос обслуживается
        // новым экземпляром канала.
        let mut file = unsafe { File::from_raw_handle(pipe as *mut c_void) };
        let mut text = String::new();
        if file.read_to_string(&mut text).is_err() {
            text.clear();
        }
        drop(file);

        let paths: Vec<PathBuf> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect();

        crate::log::info(&format!("запрос от второй копии: файлов {}", paths.len()));
        if tx.send(paths).is_err() {
            return;
        }
    }
}

fn forward(paths: &[PathBuf]) -> bool {
    let payload = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let name = wide(PIPE_NAME);

    // Первая копия могла ещё не выставить следующий экземпляр канала — ждём.
    for _ in 0..40 {
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            let mut file = unsafe { File::from_raw_handle(handle as *mut c_void) };
            let written = file.write_all(payload.as_bytes()).is_ok();
            let _ = file.flush();
            return written;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
