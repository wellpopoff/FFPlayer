use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Полезная нагрузка собирается скриптом scripts\build-installer.ps1 в dist\payload.zip
    // (x64) или dist\payload-x86.zip (x86) и встраивается в установщик как есть.
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let payload_name = if arch == "x86" {
        "payload-x86.zip"
    } else {
        "payload.zip"
    };
    let payload = manifest.join("..").join("dist").join(payload_name);
    println!("cargo:rerun-if-changed={}", payload.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target = out_dir.join("payload.zip");
    if payload.exists() {
        std::fs::copy(&payload, &target).expect("не удалось скопировать payload.zip");
    } else {
        // Без набора установщик всё равно должен собираться (CI, cargo clippy):
        // встраиваем пустой zip, а при запуске сработает проверка REQUIRED_FILES.
        println!(
            "cargo:warning=не найден {} — встраиваю пустой набор (сборка без FFmpeg)",
            payload.display()
        );
        let empty_zip: [u8; 22] = [
            0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        std::fs::write(&target, empty_zip).expect("не удалось записать пустой payload.zip");
    }

    // Манифест Common Controls v6 обязателен для native-windows-gui:
    // без него comctl32 v5 не отдаёт SetWindowSubclass/DefSubclassProc и exe
    // падает на загрузке с 0xC0000139.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_manifest(&manifest, &out_dir);
    }
}

fn embed_manifest(manifest_dir: &Path, out_dir: &Path) {
    let rc_file = manifest_dir.join("app.rc");
    println!(
        "cargo:rerun-if-changed={}",
        manifest_dir
            .join("..")
            .join("assets")
            .join("ffplayer.ico")
            .display()
    );
    println!("cargo:rerun-if-changed={}", rc_file.display());
    println!(
        "cargo:rerun-if-changed={}",
        manifest_dir.join("installer.manifest").display()
    );

    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe не найден — манифест Common Controls не встроен");
        return;
    };

    let res = out_dir.join("app.res");
    let status = Command::new(&rc)
        .current_dir(manifest_dir)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&rc_file)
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
