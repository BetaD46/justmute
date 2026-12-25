//! Tiny append-only log file. Useful for diagnosing audio/driver problems on
//! machines where the app runs without a console.

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Mutex;

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::config;

static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn init() {
    let dir = config::base_dir();
    let _create_result = std::fs::create_dir_all(&dir);
    #[cfg(debug_assertions)]
    eprintln!(
        "[debug] logging dir={:?} create={:?}",
        dir,
        _create_result.as_ref().err()
    );
    let path = config::log_path();
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 1_500_000 {
            let old = dir.join("justmute.old.log");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&path, &old);
        }
    }
}

pub fn info(message: &str) {
    write("INFO", message);
}

pub fn warn(message: &str) {
    write("WARN", message);
}

fn timestamp() -> String {
    unsafe {
        let t = GetLocalTime();
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
}

fn write(level: &str, message: &str) {
    let line = format!("[{}] [{level}] {message}\n", timestamp());
    #[cfg(debug_assertions)]
    eprintln!("{}", line.trim_end());
    let _guard = LOG_LOCK.lock();
    let path = config::log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    } else {
        #[cfg(debug_assertions)]
        eprintln!(
            "[debug] log open failed: {:?}",
            std::io::Error::last_os_error()
        );
    }
}
