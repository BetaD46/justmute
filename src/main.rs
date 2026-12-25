#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod config;
mod hotkey;
mod logging;
mod overlay;
#[allow(dead_code)]
mod render;
mod settings;
mod sound;
mod tray;
mod winutil;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, SetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, MessageBoxW, PostMessageW, RegisterWindowMessageW,
    ASFW_ANY, HWND_BROADCAST, MB_ICONERROR, MB_OK,
};

use winutil::wide;

fn main() {
    winutil::set_dpi_awareness();
    logging::init();
    let args: Vec<String> = std::env::args().collect();
    let autostart = args.iter().any(|a| a == "--autostart");
    let toggle_request = args.iter().any(|a| a == "--toggle");
    let quit_request = args.iter().any(|a| a == "--quit");
    let elevated_restart = args.iter().any(|a| a == "--elevated-restart");
    let adopt_mute = args.iter().any(|a| a == "--adopt-mute");

    // Single instance. A second launch brings the existing settings window up.
    // `--elevated-restart` is the internal handoff used when the current
    // instance relaunches itself through UAC: the old instance is still
    // shutting down, so the new elevated instance must not be turned into a
    // "show settings" broadcast.
    let mutex_name = wide("Local\\JustMute.SingleInstance");
    let mut _instance_mutex = None;
    let mut already_running = false;
    let mut mutex_error: Option<String> = None;
    unsafe {
        SetLastError(ERROR_SUCCESS);
        match CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) {
            Ok(handle) => {
                already_running = GetLastError() == ERROR_ALREADY_EXISTS;
                _instance_mutex = Some(handle);
            }
            Err(e) => {
                mutex_error = Some(e.to_string());
            }
        }
    }
    // A named mutex created by a higher-integrity instance may be inaccessible
    // (ERROR_ACCESS_DENIED) to a lower-integrity second launch. Finding the
    // hidden controller window works across integrity levels, so use it both
    // as a fallback existence check and as the direct message target.
    let controller_class = wide(app::CONTROLLER_CLASS);
    let controller = unsafe {
        FindWindowW(PCWSTR(controller_class.as_ptr()), PCWSTR::null()).unwrap_or_default()
    };
    if !controller.0.is_null() {
        already_running = true;
    }
    if let Some(error) = mutex_error {
        if !already_running {
            logging::warn(&format!("创建单实例互斥量失败：{error}"));
        }
    }
    if already_running && !elevated_restart {
        let msg_name = wide("JustMute.ShowSettings");
        let msg = unsafe { RegisterWindowMessageW(PCWSTR(msg_name.as_ptr())) };
        let wp = if toggle_request {
            windows::Win32::Foundation::WPARAM(1)
        } else if quit_request {
            windows::Win32::Foundation::WPARAM(2)
        } else {
            windows::Win32::Foundation::WPARAM(0)
        };
        if wp.0 == 0 {
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
        }
        let delivered = if !controller.0.is_null() {
            unsafe { PostMessageW(Some(controller), msg, wp, Default::default()).is_ok() }
        } else {
            false
        };
        if !delivered {
            // Fallback for the rare case where the controller window is not
            // discoverable (for example during a very early startup).
            unsafe {
                let _ = PostMessageW(Some(HWND_BROADCAST), msg, wp, Default::default());
            }
        }
        logging::info(if toggle_request {
            "检测到已有实例，已请求其切换麦克风静音"
        } else if quit_request {
            "检测到已有实例，已请求其退出"
        } else {
            "检测到已有实例，已请求其显示设置窗口"
        });
        return;
    }
    if (toggle_request || quit_request) && !already_running {
        logging::info("没有运行中的 JustMute 实例，命令未执行");
        return;
    }
    if elevated_restart {
        logging::info("以管理员身份重新启动的交接流程");
    }

    let co_owned = unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_ok() {
            true
        } else if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            false
        } else {
            logging::warn(&format!("CoInitializeEx 失败：{hr:?}"));
            false
        }
    };

    let result = app::run(autostart, elevated_restart, adopt_mute);
    if co_owned {
        unsafe {
            CoUninitialize();
        }
    }
    if let Err(error) = result {
        logging::warn(&format!("启动失败：{error}"));
        if !autostart {
            let text = wide(&error);
            let caption = wide("JustMute 启动失败");
            unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(text.as_ptr()),
                    PCWSTR(caption.as_ptr()),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
}
