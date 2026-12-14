//! Интеграция с оболочкой Windows: ассоциации файлов в HKCU\Software\Classes
//! (без прав администратора), команда «Открыть с помощью» и плеер по умолчанию
//! для поддерживаемых расширений.

use std::path::Path;

use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
use winreg::RegKey;

pub const PROGID: &str = "FFPlayer.Video";
pub const APP_NAME: &str = "FFPlayer.exe";

pub const EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "3gp", "vob", "rmvb", "rm", "asf", "mts", "divx", "f4v", "m2v", "mxf", "ogm",
];

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("реестр: {e}")
}

pub fn register(exe: &Path) -> Result<(), String> {
    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes", KEY_ALL_ACCESS)
        .map_err(err)?;

    let exe_str = exe.to_string_lossy().to_string();
    let command = format!("\"{exe_str}\" \"%1\"");

    let (progid, _) = classes.create_subkey(PROGID).map_err(err)?;
    progid.set_value("", &"Видеофайл FFPlayer").map_err(err)?;

    let (icon, _) = progid.create_subkey("DefaultIcon").map_err(err)?;
    icon.set_value("", &format!("{exe_str},0")).map_err(err)?;

    let (open, _) = progid.create_subkey("shell\\open").map_err(err)?;
    open.set_value("FriendlyAppName", &"FFPlayer")
        .map_err(err)?;
    let (open_cmd, _) = progid.create_subkey("shell\\open\\command").map_err(err)?;
    open_cmd.set_value("", &command).map_err(err)?;

    let (play, _) = progid.create_subkey("shell\\play\\command").map_err(err)?;
    play.set_value("", &command).map_err(err)?;

    for ext in EXTENSIONS {
        let (key, _) = classes
            .create_subkey(format!(".{ext}\\OpenWithProgids"))
            .map_err(err)?;
        key.set_value(PROGID, &"").map_err(err)?;
    }

    let apps = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes\\Applications", KEY_ALL_ACCESS)
        .map_err(err)?;
    let (app, _) = apps.create_subkey(APP_NAME).map_err(err)?;
    app.set_value("FriendlyAppName", &"FFPlayer").map_err(err)?;
    let (app_icon, _) = app.create_subkey("DefaultIcon").map_err(err)?;
    app_icon
        .set_value("", &format!("{exe_str},0"))
        .map_err(err)?;
    let (app_cmd, _) = app.create_subkey("shell\\open\\command").map_err(err)?;
    app_cmd.set_value("", &command).map_err(err)?;
    let (types, _) = app.create_subkey("SupportedTypes").map_err(err)?;
    for ext in EXTENSIONS {
        types.set_value(format!(".{ext}"), &"").map_err(err)?;
    }

    crate::log::info(&format!("ассоциации файлов зарегистрированы для {exe_str}"));
    Ok(())
}

pub fn unregister() -> Result<(), String> {
    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes", KEY_ALL_ACCESS)
        .map_err(err)?;

    let _ = classes.delete_subkey_all(PROGID);

    for ext in EXTENSIONS {
        if let Ok(key) =
            classes.open_subkey_with_flags(format!(".{ext}\\OpenWithProgids"), KEY_ALL_ACCESS)
        {
            let _ = key.delete_value(PROGID);
        }
    }

    let apps = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes\\Applications", KEY_ALL_ACCESS)
        .map_err(err)?;
    let _ = apps.delete_subkey_all(APP_NAME);

    crate::log::info("ассоциации файлов удалены");
    Ok(())
}
