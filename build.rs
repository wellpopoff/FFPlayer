//! Встраивает иконку приложения в ffplayer.exe.
//!
//! Ресурсы компилируются `rc.exe` из Windows SDK (как и у установщика).
//! Если SDK нет, сборка продолжается без иконки — только с предупреждением.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/ffplayer.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    embed_icon();
}

fn embed_icon() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe не найден — иконка не встроена");
        return;
    };

    let res = out_dir.join("app.res");
    let status = Command::new(&rc)
        .current_dir(&manifest_dir)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg("app.rc")
        .status();

    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg={}", res.display()),
        Ok(s) => println!("cargo:warning=rc.exe завершился с кодом {s}"),
        Err(e) => println!("cargo:warning=rc.exe не запустился: {e}"),
    }
}

fn find_rc() -> Option<PathBuf> {
    if let Ok(out) = Command::new("where").arg("rc.exe").output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().next() {
                let path = PathBuf::from(line.trim());
                if path.exists() {
                    return Some(path);
                }
            }
        }
    }

    let mut best: Option<(String, PathBuf)> = None;
    for root in [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ] {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let candidate = entry.path().join("x64").join("rc.exe");
            if candidate.exists() {
                let version = entry.file_name().to_string_lossy().into_owned();
                if best
                    .as_ref()
                    .map(|(current, _)| version > *current)
                    .unwrap_or(true)
                {
                    best = Some((version, candidate));
                }
            }
        }
    }
    best.map(|(_, path)| path)
}
