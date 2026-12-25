//! System tray icon (notification-area icon), state icon switching, tooltip
//! updates and balloon notifications.

use std::mem::size_of;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR, NIIF_INFO,
    NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadIconW, LoadImageW, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR,
    LR_SHARED, SM_CXSMICON,
};

pub const WM_TRAY: u32 = 0x8000 + 1;
const TRAY_UID: u32 = 1;

pub const APP_ICON_RES: usize = 1;
const TRAY_ON_RES: usize = 101;
const TRAY_OFF_RES: usize = 102;
const TRAY_ERROR_RES: usize = 103;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayVisual {
    On,
    Muted,
    Error,
}

pub struct Tray {
    hwnd: HWND,
    icon_on: HICON,
    icon_off: HICON,
    icon_error: HICON,
    visual: TrayVisual,
    added: bool,
    tooltip: String,
    last_error: u32,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON).max(16);
            let on = load_icon_resource(TRAY_ON_RES, size).unwrap_or_else(stock_icon);
            let off = load_icon_resource(TRAY_OFF_RES, size).unwrap_or_else(stock_icon);
            let error = load_icon_resource(TRAY_ERROR_RES, size).unwrap_or_else(stock_icon);
            #[cfg(debug_assertions)]
            eprintln!(
                "[debug] tray icons size={size}: on={:?} off={:?} err={:?}",
                on.0, off.0, error.0
            );
            Self {
                hwnd,
                icon_on: on,
                icon_off: off,
                icon_error: error,
                visual: TrayVisual::On,
                added: false,
                tooltip: String::new(),
                last_error: 0,
            }
        }
    }

    pub fn is_added(&self) -> bool {
        self.added
    }

    /// Win32 error from the most recent failed `NIM_ADD` attempt (0 if none).
    pub fn last_error(&self) -> u32 {
        self.last_error
    }

    pub fn remove(&mut self) {
        if self.added {
            let data = self.base_data();
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
            self.added = false;
        }
    }

    pub fn add(&mut self) -> bool {
        if self.added {
            return true;
        }
        let mut data = self.base_data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = self.icon_for(self.visual);
        fill_tip(&mut data.szTip, &self.tooltip);
        let ok = unsafe {
            windows::Win32::Foundation::SetLastError(windows::Win32::Foundation::ERROR_SUCCESS);
            Shell_NotifyIconW(NIM_ADD, &data).as_bool()
        };
        if ok {
            self.added = true;
            self.last_error = 0;
        } else {
            let last = unsafe { windows::Win32::Foundation::GetLastError() };
            self.last_error = last.0;
            #[cfg(debug_assertions)]
            eprintln!(
                "[debug] NIM_ADD failed last_error={} cbSize={} hwnd={:?} icon={:?} flags={:?}",
                last.0, data.cbSize, data.hWnd.0, data.hIcon.0, data.uFlags.0
            );
        }
        ok
    }

    pub fn re_add(&mut self) -> bool {
        self.added = false;
        self.add()
    }

    /// Update icon and tooltip; cheap no-op when nothing changed.
    pub fn update(&mut self, visual: TrayVisual, tooltip: &str) {
        let visual_changed = visual != self.visual;
        let tip_changed = tooltip != self.tooltip;
        if !visual_changed && !tip_changed {
            return;
        }
        self.visual = visual;
        self.tooltip.clear();
        self.tooltip.push_str(tooltip);
        if !self.added {
            return;
        }
        let mut data = self.base_data();
        data.uFlags = NIF_TIP;
        if visual_changed {
            data.uFlags |= NIF_ICON;
            data.hIcon = self.icon_for(visual);
        }
        fill_tip(&mut data.szTip, &self.tooltip);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    pub fn show_balloon(&self, title: &str, text: &str, warning: bool) {
        if !self.added {
            return;
        }
        let mut data = self.base_data();
        data.uFlags = NIF_INFO;
        copy_into(&mut data.szInfoTitle, title);
        copy_into(&mut data.szInfo, text);
        data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        data.Anonymous.uVersion = 0;
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    pub fn show_error_balloon(&self, title: &str, text: &str) {
        if !self.added {
            return;
        }
        let mut data = self.base_data();
        data.uFlags = NIF_INFO;
        copy_into(&mut data.szInfoTitle, title);
        copy_into(&mut data.szInfo, text);
        data.dwInfoFlags = NIIF_ERROR;
        data.Anonymous.uVersion = 0;
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    fn icon_for(&self, visual: TrayVisual) -> HICON {
        match visual {
            TrayVisual::On => self.icon_on,
            TrayVisual::Muted => self.icon_off,
            TrayVisual::Error => self.icon_error,
        }
    }

    fn base_data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_UID;
        data.hIcon = self.icon_for(self.visual);
        fill_tip(&mut data.szTip, &self.tooltip);
        data
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}

fn load_icon_resource(res_id: usize, size: i32) -> Option<HICON> {
    unsafe {
        let hmodule = GetModuleHandleW(None).ok()?;
        let handle = LoadImageW(
            Some(HINSTANCE(hmodule.0)),
            PCWSTR(res_id as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .ok()?;
        Some(HICON(handle.0))
    }
}

fn stock_icon() -> HICON {
    unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() }
}

fn fill_tip(dst: &mut [u16; 128], text: &str) {
    copy_into(dst, text);
}

fn copy_into<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    for (i, unit) in text.encode_utf16().take(N - 1).enumerate() {
        dst[i] = unit;
    }
}

/// Load the main application icon as an HICON, used by the settings window.
pub fn load_app_icon() -> Option<HICON> {
    unsafe {
        let hmodule = GetModuleHandleW(None).ok()?;
        let handle = LoadImageW(
            Some(HINSTANCE(hmodule.0)),
            PCWSTR(APP_ICON_RES as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .ok()?;
        Some(HICON(handle.0))
    }
}

#[allow(dead_code)]
pub fn tooltip_for(
    hotkey: &str,
    snapshot: &crate::audio::AudioSnapshot,
    transient_error: Option<&str>,
) -> String {
    let mut s = String::from("JustMute");
    if let Some(err) = transient_error {
        s.push_str(" — 操作失败\n");
        s.push_str(err);
    } else if let Some(err) = &snapshot.error {
        s.push_str(" — 麦克风不可用\n");
        s.push_str(err);
    } else if snapshot.muted == Some(true) {
        s.push_str(" — 麦克风已静音\n");
        s.push_str(&snapshot.device_name);
    } else {
        s.push_str(" — 麦克风开启\n");
        s.push_str(&snapshot.device_name);
    }
    s.push_str("\n");
    s.push_str(hotkey);
    s.push_str(" 切换静音");
    s
}
