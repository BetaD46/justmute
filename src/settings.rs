//! Native settings window built from Win32 common controls, with a
//! GDI-painted header/cards that match the floating badge's visual language.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_BOLD, FW_NORMAL,
    FW_SEMIBOLD, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    TBM_SETLINESIZE, TBM_SETPAGESIZE, TBM_SETPOS, TBM_SETRANGEMAX, TBM_SETRANGEMIN, TBS_HORZ,
    TBS_NOTICKS,
};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DrawIconEx, GetClientRect, GetWindowLongPtrW,
    IsDialogMessageW, KillTimer, LoadCursorW, RegisterClassExW, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, BM_GETCHECK,
    BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CBS_DROPDOWNLIST, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CS_HREDRAW, CS_VREDRAW, DI_NORMAL, GWLP_USERDATA, IDC_ARROW,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNORMAL, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_HSCROLL,
    WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_NCDESTROY, WM_PAINT, WM_SETFONT, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_TIMER, WM_USER, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_EX_APPWINDOW, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::app::{App, WM_APP_SETTINGS_CLOSED};
use crate::audio::{AudioSnapshot, CaptureDeviceInfo};
use crate::config::Config;
use crate::hotkey::{hotkey_from_current_state, is_modifier_vk, Hotkey};
use crate::render::{BadgeState, LevelVisualization, OverlayTheme};
use crate::sound::Cue;
use crate::winutil::{dpi_for_window, monitor_work_area_at, scale};

const CLASS_NAME: &str = "JustMute.SettingsWindow";
const TIMER_ID: usize = 0x4A53; // "JS"
const SUBCLASS_ID: usize = 0x4A48;
const CLIENT_W: i32 = 560;
const CLIENT_H: i32 = 806;
const HEADER_H: i32 = 72;
const CARD_X: i32 = 20;
const CARD_RADIUS: i32 = 14;

// Dialog IDs: the save button is the default button and cancel is IDCANCEL,
// so IsDialogMessageW handles Enter / Esc / Tab natively.
const ID_SAVE: i32 = 1; // IDOK
const ID_CANCEL: i32 = 2; // IDCANCEL
const ID_HOTKEY_BTN: i32 = 101;
const ID_DEVICE_COMBO: i32 = 102;
const ID_CUES_CHECK: i32 = 103;
const ID_VOLUME_COMBO: i32 = 104;
const ID_PREVIEW_BTN: i32 = 105;
const ID_OVERLAY_CHECK: i32 = 106;
const ID_CLICKTHROUGH_CHECK: i32 = 107;
const ID_OPACITY_SLIDER: i32 = 108;
const ID_RESET_POS_BTN: i32 = 109;
const ID_AUTOSTART_CHECK: i32 = 110;
const ID_RESTORE_CHECK: i32 = 111;
const ID_THEME_COMBO: i32 = 112;
const ID_LEVEL_COMBO: i32 = 113;
const ID_CORNER_SLIDER: i32 = 114;
const ID_CORNER_RESET_BTN: i32 = 115;
const ID_APPLY_BTN: i32 = 116;

const BN_CLICKED: u32 = 0;
const CBN_SELCHANGE: u32 = 1;

const SETTINGS_STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE = {
    windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
        WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0,
    )
};
const SETTINGS_EX_STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE = WS_EX_APPWINDOW;

static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

// Card top positions (logical px at 96 DPI).
const CARD1_Y: i32 = 86;
const CARD1_H: i32 = 74;
const CARD2_Y: i32 = 168;
const CARD2_H: i32 = 100;
const CARD3_Y: i32 = 276;
const CARD3_H: i32 = 88;
const CARD4_Y: i32 = 372;
const CARD4_H: i32 = 270;
const CARD5_Y: i32 = 650;
const CARD5_H: i32 = 82;
const FOOTER_ERROR_Y: i32 = 740;
const FOOTER_BUTTON_Y: i32 = 762;

#[derive(Clone, Debug)]
pub struct SettingsDraft {
    pub hotkey: Hotkey,
    pub mute_device: Option<String>,
    pub cues_enabled: bool,
    pub cue_volume: u8,
    pub overlay_enabled: bool,
    pub overlay_click_through: bool,
    pub overlay_opacity: u8,
    pub overlay_theme: OverlayTheme,
    pub overlay_corner_radius: u8,
    pub overlay_level_visualization: LevelVisualization,
    pub start_on_login: bool,
    pub restore_on_exit: bool,
    pub reset_position: bool,
}

#[derive(Default)]
struct Controls {
    hotkey_btn: HWND,
    device_combo: HWND,
    cues_check: HWND,
    volume_combo: HWND,
    preview_btn: HWND,
    overlay_check: HWND,
    clickthrough_check: HWND,
    theme_combo: HWND,
    level_combo: HWND,
    corner_slider: HWND,
    corner_reset_btn: HWND,
    opacity_slider: HWND,
    reset_pos_btn: HWND,
    autostart_check: HWND,
    restore_check: HWND,
    apply_btn: HWND,
    save_btn: HWND,
    cancel_btn: HWND,
}

impl Controls {
    fn iter(&self) -> [HWND; 18] {
        [
            self.hotkey_btn,
            self.device_combo,
            self.cues_check,
            self.volume_combo,
            self.preview_btn,
            self.overlay_check,
            self.clickthrough_check,
            self.theme_combo,
            self.level_combo,
            self.corner_slider,
            self.corner_reset_btn,
            self.opacity_slider,
            self.reset_pos_btn,
            self.autostart_check,
            self.restore_check,
            self.apply_btn,
            self.save_btn,
            self.cancel_btn,
        ]
    }
}

struct Fonts {
    header_title: HFONT,
    header_sub: HFONT,
    header_status: HFONT,
    section: HFONT,
    body: HFONT,
    hint: HFONT,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            header_title: HFONT::default(),
            header_sub: HFONT::default(),
            header_status: HFONT::default(),
            section: HFONT::default(),
            body: HFONT::default(),
            hint: HFONT::default(),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in [
                self.header_title,
                self.header_sub,
                self.header_status,
                self.section,
                self.body,
                self.hint,
            ] {
                if !font.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                }
            }
        }
    }
}

#[derive(Default)]
struct Brushes {
    background: HBRUSH,
    card: HBRUSH,
    header: HBRUSH,
    white: HBRUSH,
    border: HPEN,
}

impl Brushes {
    fn new() -> Self {
        unsafe {
            Self {
                background: CreateSolidBrush(colorref(0xF3, 0xF5, 0xF7)),
                card: CreateSolidBrush(colorref(0xFF, 0xFF, 0xFF)),
                header: CreateSolidBrush(colorref(0x14, 0x17, 0x1D)),
                white: CreateSolidBrush(colorref(0xFF, 0xFF, 0xFF)),
                border: CreatePen(PS_SOLID, 1, colorref(0xE2, 0xE6, 0xEC)),
            }
        }
    }
}

impl Drop for Brushes {
    fn drop(&mut self) {
        unsafe {
            for brush in [self.background, self.card, self.header, self.white] {
                if !brush.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                }
            }
            if !self.border.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.border.0));
            }
        }
    }
}

pub struct Settings {
    hwnd: HWND,
    controller: HWND,
    app: *mut App,
    controls: Controls,
    draft: SettingsDraft,
    devices: Vec<Option<String>>,
    volume_values: Vec<u8>,
    capturing_hotkey: bool,
    error: String,
    fonts: Fonts,
    brushes: Brushes,
    app_icon: windows::Win32::UI::WindowsAndMessaging::HICON,
    dpi: u32,
    status_state: BadgeState,
    icon_loaded: bool,
}

impl Settings {
    pub fn open(
        app: *mut App,
        cfg: &Config,
        snapshot: &AudioSnapshot,
        capture_devices: &[CaptureDeviceInfo],
    ) -> Result<Box<Self>, String> {
        unsafe {
            let hmodule = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
            let hinstance = HINSTANCE(hmodule.0);
            ensure_class(hinstance)?;
            let class = crate::winutil::wide(CLASS_NAME);
            let title = crate::winutil::wide("JustMute 设置");
            let hwnd = CreateWindowExW(
                SETTINGS_EX_STYLE,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                SETTINGS_STYLE,
                windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
                windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
                640,
                760,
                None,
                None,
                Some(hinstance),
                None,
            )
            .map_err(|e| format!("创建设置窗口失败：{e}"))?;

            let status_state = state_from_snapshot(snapshot);
            let draft = SettingsDraft {
                hotkey: cfg.hotkey,
                mute_device: cfg.mute_device.clone(),
                cues_enabled: cfg.cues_enabled,
                cue_volume: cfg.cue_volume,
                overlay_enabled: cfg.overlay_enabled,
                overlay_click_through: cfg.overlay_click_through,
                overlay_opacity: cfg.overlay_opacity,
                overlay_theme: cfg.overlay_theme,
                overlay_corner_radius: cfg.effective_overlay_corner_radius(),
                overlay_level_visualization: cfg.overlay_level_visualization,
                start_on_login: cfg.start_on_login,
                restore_on_exit: cfg.restore_on_exit,
                reset_position: false,
            };
            let app_icon = crate::tray::load_app_icon().unwrap_or_default();
            let icon_loaded = !app_icon.is_invalid();
            let mut settings = Box::new(Self {
                hwnd,
                controller: (*app).hwnd,
                app,
                controls: Controls::default(),
                draft,
                devices: Vec::new(),
                volume_values: Vec::new(),
                capturing_hotkey: false,
                error: String::new(),
                fonts: Fonts::default(),
                brushes: Brushes::new(),
                app_icon,
                dpi: dpi_for_window(hwnd).max(96),
                status_state,
                icon_loaded,
            });
            let ptr = &mut *settings as *mut Settings as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr);
            if let Err(e) = settings.build_ui(hinstance, capture_devices, cfg) {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
            Ok(settings)
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn bring_to_front(&self) {
        crate::winutil::show_and_foreground(self.hwnd);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn build_ui(
        &mut self,
        hinstance: HINSTANCE,
        capture_devices: &[CaptureDeviceInfo],
        cfg: &Config,
    ) -> Result<(), String> {
        self.dpi = dpi_for_window(self.hwnd).max(96);
        let fonts = self.make_fonts(self.dpi);
        self.create_controls(hinstance)?;
        self.install_fonts(fonts);
        self.populate(capture_devices, cfg);
        self.layout_controls();
        self.apply_window_bounds(None);

        let ptr = self as *mut Settings as usize;
        unsafe {
            let _ = SetWindowSubclass(
                self.controls.hotkey_btn,
                Some(hotkey_subclass_proc),
                SUBCLASS_ID,
                ptr,
            );
            let _ = SetTimer(Some(self.hwnd), TIMER_ID, 500, None);
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
        Ok(())
    }

    fn make_fonts(&self, dpi: u32) -> Fonts {
        unsafe {
            let make = |pt_tenths: f32, weight: i32| -> HFONT {
                let height = -((pt_tenths * dpi as f32 / 720.0).round() as i32).max(1);
                let face = crate::winutil::wide("Microsoft YaHei UI");
                CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                    PCWSTR(face.as_ptr()),
                )
            };
            Fonts {
                header_title: make(205.0, FW_BOLD.0 as i32),
                header_sub: make(92.0, FW_NORMAL.0 as i32),
                header_status: make(98.0, FW_SEMIBOLD.0 as i32),
                section: make(100.0, FW_SEMIBOLD.0 as i32),
                body: make(91.0, FW_NORMAL.0 as i32),
                hint: make(81.0, FW_NORMAL.0 as i32),
            }
        }
    }

    fn install_fonts(&mut self, new_fonts: Fonts) {
        for control in self.controls.iter() {
            if !control.is_invalid() {
                send_msg(control, WM_SETFONT, new_fonts.body.0 as usize, 1);
            }
        }
        self.fonts = new_fonts;
    }

    fn create_controls(&mut self, hinstance: HINSTANCE) -> Result<(), String> {
        let hwnd = self.hwnd;
        fn make_child(
            parent: HWND,
            hinstance: HINSTANCE,
            class: PCWSTR,
            text: &str,
            style: u32,
            id: i32,
        ) -> Result<HWND, String> {
            let w = crate::winutil::wide(text);
            unsafe {
                CreateWindowExW(
                    windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
                    class,
                    PCWSTR(w.as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                        style | WS_CHILD.0 | WS_VISIBLE.0,
                    ),
                    0,
                    0,
                    10,
                    10,
                    Some(parent),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                        id as isize as *mut c_void,
                    )),
                    Some(hinstance),
                    None,
                )
            }
            .map_err(|e| format!("创建设置控件失败（{id}）：{e}"))
        }

        let button_class = crate::winutil::wide("BUTTON");
        let combo_class = crate::winutil::wide("COMBOBOX");
        let trackbar_class = crate::winutil::wide("msctls_trackbar32");
        let hb = PCWSTR(button_class.as_ptr());
        let cb = PCWSTR(combo_class.as_ptr());
        let tb = PCWSTR(trackbar_class.as_ptr());

        let c = &mut self.controls;
        c.hotkey_btn = make_child(
            hwnd,
            hinstance,
            hb,
            &self.draft.hotkey.pretty_label(),
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            ID_HOTKEY_BTN,
        )?;
        c.device_combo = make_child(
            hwnd,
            hinstance,
            cb,
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            ID_DEVICE_COMBO,
        )?;
        c.cues_check = make_child(
            hwnd,
            hinstance,
            hb,
            "切换时播放提示音",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            ID_CUES_CHECK,
        )?;
        c.volume_combo = make_child(
            hwnd,
            hinstance,
            cb,
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            ID_VOLUME_COMBO,
        )?;
        c.preview_btn = make_child(
            hwnd,
            hinstance,
            hb,
            "试听",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            ID_PREVIEW_BTN,
        )?;
        c.overlay_check = make_child(
            hwnd,
            hinstance,
            hb,
            "显示悬浮状态窗（始终置顶）",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            ID_OVERLAY_CHECK,
        )?;
        c.clickthrough_check = make_child(
            hwnd,
            hinstance,
            hb,
            "点击穿透（锁定位置，不在悬浮窗响应鼠标）",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            ID_CLICKTHROUGH_CHECK,
        )?;
        c.theme_combo = make_child(
            hwnd,
            hinstance,
            cb,
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            ID_THEME_COMBO,
        )?;
        c.level_combo = make_child(
            hwnd,
            hinstance,
            cb,
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            ID_LEVEL_COMBO,
        )?;
        c.corner_slider = make_child(
            hwnd,
            hinstance,
            tb,
            "",
            WS_TABSTOP.0 | TBS_HORZ | TBS_NOTICKS,
            ID_CORNER_SLIDER,
        )?;
        c.corner_reset_btn = make_child(
            hwnd,
            hinstance,
            hb,
            "主题默认",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            ID_CORNER_RESET_BTN,
        )?;
        c.opacity_slider = make_child(
            hwnd,
            hinstance,
            tb,
            "",
            WS_TABSTOP.0 | TBS_HORZ | TBS_NOTICKS,
            ID_OPACITY_SLIDER,
        )?;
        c.reset_pos_btn = make_child(
            hwnd,
            hinstance,
            hb,
            "恢复默认位置",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            ID_RESET_POS_BTN,
        )?;
        c.autostart_check = make_child(
            hwnd,
            hinstance,
            hb,
            "登录 Windows 时自动启动 JustMute",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            ID_AUTOSTART_CHECK,
        )?;
        c.restore_check = make_child(
            hwnd,
            hinstance,
            hb,
            "退出时恢复由 JustMute 静音的麦克风",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            ID_RESTORE_CHECK,
        )?;
        c.apply_btn = make_child(
            hwnd,
            hinstance,
            hb,
            "应用",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            ID_APPLY_BTN,
        )?;
        c.save_btn = make_child(
            hwnd,
            hinstance,
            hb,
            "保存并应用",
            WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            ID_SAVE,
        )?;
        c.cancel_btn = make_child(
            hwnd,
            hinstance,
            hb,
            "取消",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            ID_CANCEL,
        )?;
        Ok(())
    }

    fn populate(&mut self, capture_devices: &[CaptureDeviceInfo], cfg: &Config) {
        {
            let combo = self.controls.device_combo;
            let mut devices: Vec<Option<String>> = vec![None];
            self.add_combo_item(combo, "跟随系统默认通信麦克风（推荐）");
            for info in capture_devices {
                let mut label = info.name.clone();
                if info.is_default_communications {
                    label.push_str("  · 默认通信");
                }
                if info.muted == Some(true) {
                    label.push_str("  · 已静音");
                }
                self.add_combo_item(combo, &label);
                devices.push(Some(info.id.clone()));
            }
            let mut selected = 0usize;
            if let Some(pinned) = &cfg.mute_device {
                if let Some(idx) = devices
                    .iter()
                    .position(|d| d.as_deref() == Some(pinned.as_str()))
                {
                    selected = idx;
                } else {
                    self.add_combo_item(combo, "已固定的麦克风（当前不可用）");
                    devices.push(Some(pinned.clone()));
                    selected = devices.len() - 1;
                }
            }
            send_msg(combo, CB_SETCURSEL, selected, 0);
            self.devices = devices;

            // Volume choices.
            let mut volumes = vec![30u8, 55, 80, 100];
            let wanted_volume = cfg.cue_volume.min(100);
            if !volumes.contains(&wanted_volume) {
                volumes.push(wanted_volume);
            }
            volumes.sort_unstable();
            let labels = |v: u8| -> String {
                match v {
                    30 => "轻 (30%)".into(),
                    55 => "适中 (55%)".into(),
                    80 => "明显 (80%)".into(),
                    100 => "最响 (100%)".into(),
                    other => format!("{other}%"),
                }
            };
            for &v in &volumes {
                self.add_combo_item(self.controls.volume_combo, &labels(v));
            }
            let vi = volumes
                .iter()
                .position(|&v| v == wanted_volume)
                .unwrap_or(0);
            send_msg(self.controls.volume_combo, CB_SETCURSEL, vi, 0);
            self.volume_values = volumes;

            // Appearance theme choices (original first, two new bright themes).
            for theme in OverlayTheme::ALL {
                self.add_combo_item(self.controls.theme_combo, theme.label());
            }
            let theme_idx = OverlayTheme::ALL
                .iter()
                .position(|&theme| theme == cfg.overlay_theme)
                .unwrap_or(0);
            send_msg(self.controls.theme_combo, CB_SETCURSEL, theme_idx, 0);

            // Live microphone-level visualisation choices.
            for mode in LevelVisualization::ALL {
                self.add_combo_item(self.controls.level_combo, mode.label());
            }
            let level_idx = LevelVisualization::ALL
                .iter()
                .position(|&mode| mode == cfg.overlay_level_visualization)
                .unwrap_or(0);
            send_msg(self.controls.level_combo, CB_SETCURSEL, level_idx, 0);

            // Corner-radius slider: 0..25 DIP. A config value of `None` has
            // already been resolved to the selected theme's default in
            // `SettingsDraft`; moving the slider makes it a custom override.
            let radius_min = crate::render::MIN_CORNER_RADIUS as i32;
            let radius_max = crate::render::MAX_CORNER_RADIUS as i32;
            send_msg(
                self.controls.corner_slider,
                TBM_SETRANGEMIN,
                0,
                radius_min as isize,
            );
            send_msg(
                self.controls.corner_slider,
                TBM_SETRANGEMAX,
                0,
                radius_max as isize,
            );
            send_msg(self.controls.corner_slider, TBM_SETLINESIZE, 0, 1);
            send_msg(self.controls.corner_slider, TBM_SETPAGESIZE, 0, 4);
            self.set_corner_slider(self.draft.overlay_corner_radius);

            // Opacity slider: 0..=100 %. Zero is a supported value and makes
            // the layered window completely transparent (with mouse pass-through
            // handled by Overlay until the opacity is raised again).
            send_msg(self.controls.opacity_slider, TBM_SETRANGEMIN, 0, 0);
            send_msg(self.controls.opacity_slider, TBM_SETRANGEMAX, 0, 100);
            send_msg(self.controls.opacity_slider, TBM_SETLINESIZE, 0, 1);
            send_msg(self.controls.opacity_slider, TBM_SETPAGESIZE, 0, 10);
            self.set_opacity_slider(self.draft.overlay_opacity);

            self.set_check(self.controls.cues_check, self.draft.cues_enabled);
            self.set_check(self.controls.overlay_check, self.draft.overlay_enabled);
            self.set_check(
                self.controls.clickthrough_check,
                self.draft.overlay_click_through,
            );
            self.set_check(self.controls.autostart_check, self.draft.start_on_login);
            self.set_check(self.controls.restore_check, self.draft.restore_on_exit);
        }
    }

    fn add_combo_item(&self, combo: HWND, text: &str) {
        let w = crate::winutil::wide(text);
        let _ = send_msg(combo, CB_ADDSTRING, 0, w.as_ptr() as isize);
    }

    fn set_check(&self, hwnd: HWND, checked: bool) {
        let _ = send_msg(hwnd, BM_SETCHECK, if checked { 1 } else { 0 }, 0);
    }

    fn get_check(&self, hwnd: HWND) -> bool {
        send_msg(hwnd, BM_GETCHECK, 0, 0).0 != 0
    }

    fn set_corner_slider(&self, radius: u8) {
        let clamped = radius.min(crate::render::MAX_CORNER_RADIUS as u8);
        send_msg(self.controls.corner_slider, TBM_SETPOS, 1, clamped as isize);
    }

    fn corner_slider_value(&self) -> u8 {
        // Trackbar's TBM_GETPOS is WM_USER (0x0400); windows-rs doesn't emit
        // a named constant for the zero-offset message.
        send_msg(self.controls.corner_slider, WM_USER, 0, 0)
            .0
            .clamp(
                crate::render::MIN_CORNER_RADIUS as isize,
                crate::render::MAX_CORNER_RADIUS as isize,
            ) as u8
    }

    fn set_opacity_slider(&self, opacity: u8) {
        let clamped = opacity.min(100);
        send_msg(
            self.controls.opacity_slider,
            TBM_SETPOS,
            1,
            clamped as isize,
        );
    }

    fn opacity_slider_value(&self) -> u8 {
        send_msg(self.controls.opacity_slider, WM_USER, 0, 0)
            .0
            .clamp(0, 100) as u8
    }

    /// Apply a theme's default corner radius to the draft and the slider.
    fn adopt_theme_default_radius(&mut self) {
        let radius = self.draft.overlay_theme.default_corner_radius();
        self.draft.overlay_corner_radius = radius;
        self.set_corner_slider(radius);
    }

    fn layout_controls(&mut self) {
        let d = self.dpi;
        let s = |v: i32| scale(v, d);
        let c = &self.controls;
        unsafe fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        unsafe {
            place(c.hotkey_btn, s(326), s(CARD1_Y + 28), s(196), s(31));
            place(c.device_combo, s(38), s(CARD2_Y + 46), s(484), s(240));
            place(c.cues_check, s(38), s(CARD3_Y + 31), s(260), s(22));
            place(c.volume_combo, s(354), s(CARD3_Y + 30), s(94), s(150));
            place(c.preview_btn, s(454), s(CARD3_Y + 30), s(66), s(28));
            place(c.overlay_check, s(38), s(CARD4_Y + 31), s(320), s(22));
            place(c.clickthrough_check, s(38), s(CARD4_Y + 55), s(455), s(22));
            place(c.theme_combo, s(100), s(CARD4_Y + 84), s(184), s(160));
            place(c.level_combo, s(360), s(CARD4_Y + 84), s(162), s(160));
            place(c.corner_slider, s(82), s(CARD4_Y + 115), s(282), s(30));
            place(c.corner_reset_btn, s(440), s(CARD4_Y + 114), s(82), s(28));
            place(c.opacity_slider, s(100), s(CARD4_Y + 152), s(228), s(30));
            place(c.reset_pos_btn, s(398), s(CARD4_Y + 152), s(124), s(30));
            place(c.autostart_check, s(38), s(CARD5_Y + 31), s(340), s(22));
            place(c.restore_check, s(38), s(CARD5_Y + 55), s(460), s(22));
            place(c.cancel_btn, s(252), s(FOOTER_BUTTON_Y), s(72), s(32));
            place(c.apply_btn, s(332), s(FOOTER_BUTTON_Y), s(72), s(32));
            place(c.save_btn, s(412), s(FOOTER_BUTTON_Y), s(110), s(32));
        }
        let _ = c;
        let _ = s;
    }

    fn apply_window_bounds(&mut self, suggested_pos: Option<(i32, i32)>) {
        let d = self.dpi;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: scale(CLIENT_W, d),
            bottom: scale(CLIENT_H, d),
        };
        unsafe {
            let _ =
                AdjustWindowRectExForDpi(&mut rect, SETTINGS_STYLE, false, SETTINGS_EX_STYLE, d);
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let (mut x, mut y) = if let Some((px, py)) = suggested_pos {
            (px, py)
        } else {
            let work = monitor_work_area_at(0, 0);
            let wx = work.left + ((work.right - work.left - width) / 2).max(0);
            let wy = work.top + ((work.bottom - work.top - height) / 2).max(0);
            (wx, wy)
        };
        let work = monitor_work_area_at(x + width / 2, y + height / 2);
        x = x.clamp(work.left, (work.right - width).max(work.left));
        y = y.clamp(work.top, (work.bottom - height).max(work.top));
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    fn on_dpi_changed(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let new_dpi = (((wparam.0 >> 16) & 0xffff) as u32).max(96);
        let suggested = unsafe { *(lparam.0 as *const RECT) };
        self.dpi = new_dpi;
        self.install_fonts(self.make_fonts(new_dpi));
        self.layout_controls();
        self.apply_window_bounds(Some((suggested.left, suggested.top)));
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    // ---- hotkey capture -------------------------------------------------

    fn begin_hotkey_capture(&mut self) {
        if self.capturing_hotkey {
            return;
        }
        self.capturing_hotkey = true;
        self.clear_error();
        unsafe {
            let _ = SetWindowTextW(
                self.controls.hotkey_btn,
                PCWSTR(crate::winutil::wide("请按下新的快捷键…").as_ptr()),
            );
            let _ = SetFocus(Some(self.controls.hotkey_btn));
            (*self.app).begin_hotkey_capture();
        }
    }

    fn finish_hotkey_capture(&mut self, candidate: Hotkey) {
        if !self.capturing_hotkey {
            return;
        }
        self.capturing_hotkey = false;
        self.draft.hotkey = candidate;
        unsafe {
            let label = crate::winutil::wide(&candidate.pretty_label());
            let _ = SetWindowTextW(self.controls.hotkey_btn, PCWSTR(label.as_ptr()));
            (*self.app).end_hotkey_capture();
        }
        self.clear_error();
    }

    fn cancel_hotkey_capture(&mut self) {
        if !self.capturing_hotkey {
            return;
        }
        self.capturing_hotkey = false;
        unsafe {
            let label = crate::winutil::wide(&self.draft.hotkey.pretty_label());
            let _ = SetWindowTextW(self.controls.hotkey_btn, PCWSTR(label.as_ptr()));
            (*self.app).end_hotkey_capture();
        }
        self.clear_error();
    }

    fn handle_capture_key(&mut self, vk: u32) -> bool {
        if !self.capturing_hotkey {
            return false;
        }
        if vk == VK_ESCAPE.0 as u32 {
            self.cancel_hotkey_capture();
            return true;
        }
        if is_modifier_vk(vk) {
            return true;
        }
        if let Some(candidate) = unsafe { hotkey_from_current_state(vk) } {
            self.finish_hotkey_capture(candidate);
        } else {
            self.set_error("快捷键至少需要 Ctrl / Alt / Shift 之一，或使用 F1–F12 功能键。");
        }
        true
    }

    // ---- draft collection / save ---------------------------------------

    fn collect_draft(&mut self) {
        self.draft.cues_enabled = self.get_check(self.controls.cues_check);
        self.draft.overlay_enabled = self.get_check(self.controls.overlay_check);
        self.draft.overlay_click_through = self.get_check(self.controls.clickthrough_check);
        self.draft.start_on_login = self.get_check(self.controls.autostart_check);
        self.draft.restore_on_exit = self.get_check(self.controls.restore_check);
        let idx = send_msg(self.controls.volume_combo, CB_GETCURSEL, 0, 0).0;
        if idx >= 0 {
            if let Some(&v) = self.volume_values.get(idx as usize) {
                self.draft.cue_volume = v;
            }
        }
        let idx = send_msg(self.controls.theme_combo, CB_GETCURSEL, 0, 0).0;
        if idx >= 0 {
            if let Some(&theme) = OverlayTheme::ALL.get(idx as usize) {
                self.draft.overlay_theme = theme;
            }
        }
        let idx = send_msg(self.controls.level_combo, CB_GETCURSEL, 0, 0).0;
        if idx >= 0 {
            if let Some(&mode) = LevelVisualization::ALL.get(idx as usize) {
                self.draft.overlay_level_visualization = mode;
            }
        }
        self.draft.overlay_corner_radius = self.corner_slider_value();
        self.draft.overlay_opacity = self.opacity_slider_value();
        let idx = send_msg(self.controls.device_combo, CB_GETCURSEL, 0, 0).0;
        if idx >= 0 {
            if let Some(device) = self.devices.get(idx as usize) {
                self.draft.mute_device = device.clone();
            }
        }
    }

    fn update_from_control(&mut self, id: i32, code: u32) {
        self.clear_error();
        match id {
            ID_DEVICE_COMBO if code == CBN_SELCHANGE => {
                let idx = send_msg(self.controls.device_combo, CB_GETCURSEL, 0, 0).0;
                if idx >= 0 {
                    if let Some(device) = self.devices.get(idx as usize) {
                        self.draft.mute_device = device.clone();
                    }
                }
            }
            ID_VOLUME_COMBO if code == CBN_SELCHANGE => {
                let idx = send_msg(self.controls.volume_combo, CB_GETCURSEL, 0, 0).0;
                if idx >= 0 {
                    if let Some(&v) = self.volume_values.get(idx as usize) {
                        self.draft.cue_volume = v;
                    }
                }
            }
            ID_THEME_COMBO if code == CBN_SELCHANGE => {
                let idx = send_msg(self.controls.theme_combo, CB_GETCURSEL, 0, 0).0;
                if idx >= 0 {
                    if let Some(&theme) = OverlayTheme::ALL.get(idx as usize) {
                        self.draft.overlay_theme = theme;
                        // The new theme brings its own arc character: reset
                        // the slider to that theme's default; the user can
                        // still drag it immediately afterwards.
                        self.adopt_theme_default_radius();
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                        }
                    }
                }
            }
            ID_LEVEL_COMBO if code == CBN_SELCHANGE => {
                let idx = send_msg(self.controls.level_combo, CB_GETCURSEL, 0, 0).0;
                if idx >= 0 {
                    if let Some(&mode) = LevelVisualization::ALL.get(idx as usize) {
                        self.draft.overlay_level_visualization = mode;
                    }
                }
            }
            ID_CUES_CHECK if code == BN_CLICKED => {
                self.draft.cues_enabled = self.get_check(self.controls.cues_check);
            }
            ID_OVERLAY_CHECK if code == BN_CLICKED => {
                self.draft.overlay_enabled = self.get_check(self.controls.overlay_check);
            }
            ID_CLICKTHROUGH_CHECK if code == BN_CLICKED => {
                self.draft.overlay_click_through = self.get_check(self.controls.clickthrough_check);
            }
            ID_AUTOSTART_CHECK if code == BN_CLICKED => {
                self.draft.start_on_login = self.get_check(self.controls.autostart_check);
            }
            ID_RESTORE_CHECK if code == BN_CLICKED => {
                self.draft.restore_on_exit = self.get_check(self.controls.restore_check);
            }
            ID_CORNER_RESET_BTN if code == BN_CLICKED => {
                self.adopt_theme_default_radius();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            _ => {}
        }
    }

    /// Collect the controls and apply the draft. Used by both 「应用」 (keep
    /// the window open) and 「保存并应用」 (close on success). Applying always
    /// persists the config and immediately updates the live overlay.
    fn try_apply(&mut self) -> bool {
        if self.capturing_hotkey {
            self.cancel_hotkey_capture();
        }
        self.collect_draft();
        let draft = self.draft.clone();
        let result = unsafe { (*self.app).apply_settings(draft) };
        match result {
            Ok(()) => {
                // A reset-position request is consumed by this apply; pressing
                // Apply again should not unexpectedly move the badge back.
                self.draft.reset_position = false;
                self.error.clear();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(e) => {
                self.set_error(&e);
                false
            }
        }
    }

    fn set_error(&mut self, message: &str) {
        self.error = message.to_string();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Show a non-validation warning in the footer (for example, tray icon
    /// registration was blocked by Windows' integrity rules).
    pub(crate) fn show_warning(&mut self, message: &str) {
        self.set_error(message);
    }

    fn clear_error(&mut self) {
        if !self.error.is_empty() {
            self.error.clear();
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    // ---- painting -------------------------------------------------------

    fn paint(&mut self, hdc: HDC) {
        unsafe {
            let mut client = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut client);
            let w = client.right;
            let d = self.dpi;
            let s = |v: i32| scale(v, d);
            FillRect(hdc, &client, self.brushes.background);

            // Header band.
            let header = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: s(HEADER_H),
            };
            FillRect(hdc, &header, self.brushes.header);

            if self.icon_loaded {
                let _ = DrawIconEx(
                    hdc,
                    s(20),
                    s(17),
                    self.app_icon,
                    s(36),
                    s(36),
                    0,
                    None,
                    DI_NORMAL,
                );
            }
            draw_text(
                hdc,
                "JustMute",
                RECT {
                    left: s(68),
                    top: s(9),
                    right: s(350),
                    bottom: s(42),
                },
                self.fonts.header_title,
                colorref(0xFF, 0xFF, 0xFF),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "一键静音 · 随时开口",
                RECT {
                    left: s(69),
                    top: s(41),
                    right: s(350),
                    bottom: s(61),
                },
                self.fonts.header_sub,
                colorref(0xA8, 0xB2, 0xC0),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let accent = self.status_state.accent();
            let status_color = colorref(accent[0], accent[1], accent[2]);
            let status_text = format!("● {}", self.status_state.title());
            draw_text(
                hdc,
                &status_text,
                RECT {
                    left: s(340),
                    top: s(19),
                    right: w - s(22),
                    bottom: s(49),
                },
                self.fonts.header_status,
                status_color,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // White cards.
            let cards = [
                (CARD1_Y, CARD1_H),
                (CARD2_Y, CARD2_H),
                (CARD3_Y, CARD3_H),
                (CARD4_Y, CARD4_H),
                (CARD5_Y, CARD5_H),
            ];
            for (y, hh) in cards {
                self.paint_card(
                    hdc,
                    s(CARD_X),
                    s(y),
                    w - s(CARD_X * 2),
                    s(hh),
                    s(CARD_RADIUS * 2),
                );
            }

            let dark = colorref(0x1B, 0x22, 0x2E);
            let body_color = colorref(0x37, 0x41, 0x51);
            let hint_color = colorref(0x6B, 0x72, 0x80);
            let title = |text: &str, card_y: i32, hdc: HDC| {
                draw_text(
                    hdc,
                    text,
                    RECT {
                        left: s(38),
                        top: s(card_y + 8),
                        right: w - s(38),
                        bottom: s(card_y + 28),
                    },
                    self.fonts.section,
                    dark,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            };

            // Card 1 — hotkey.
            title("快捷键", CARD1_Y, hdc);
            draw_text(
                hdc,
                "全局静音快捷键",
                RECT {
                    left: s(38),
                    top: s(CARD1_Y + 29),
                    right: s(310),
                    bottom: s(CARD1_Y + 48),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "点击按钮后按下新组合键；Esc 取消。",
                RECT {
                    left: s(38),
                    top: s(CARD1_Y + 48),
                    right: s(312),
                    bottom: s(CARD1_Y + 64),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Card 2 — microphone.
            title("麦克风", CARD2_Y, hdc);
            draw_text(
                hdc,
                "控制的输入设备",
                RECT {
                    left: s(38),
                    top: s(CARD2_Y + 25),
                    right: s(360),
                    bottom: s(CARD2_Y + 43),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "会议软件通常使用“默认通信”输入设备；如它固定使用别的麦克风，请在此指定。",
                RECT {
                    left: s(38),
                    top: s(CARD2_Y + 77),
                    right: w - s(38),
                    bottom: s(CARD2_Y + 94),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Card 3 — sound.
            title("声音提示", CARD3_Y, hdc);
            draw_text(
                hdc,
                "音量",
                RECT {
                    left: s(318),
                    top: s(CARD3_Y + 30),
                    right: s(352),
                    bottom: s(CARD3_Y + 48),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "静音为下行音，开启为上行音；通过系统默认输出播放。",
                RECT {
                    left: s(38),
                    top: s(CARD3_Y + 63),
                    right: w - s(38),
                    bottom: s(CARD3_Y + 80),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Card 4 — overlay.
            title("悬浮状态窗", CARD4_Y, hdc);
            draw_text(
                hdc,
                "外观主题",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 85),
                    right: s(98),
                    bottom: s(CARD4_Y + 103),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "声量可视化",
                RECT {
                    left: s(292),
                    top: s(CARD4_Y + 85),
                    right: s(356),
                    bottom: s(CARD4_Y + 103),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "圆角",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 121),
                    right: s(78),
                    bottom: s(CARD4_Y + 139),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let radius_label = format!("{} DIP", self.draft.overlay_corner_radius);
            draw_text(
                hdc,
                &radius_label,
                RECT {
                    left: s(370),
                    top: s(CARD4_Y + 121),
                    right: s(434),
                    bottom: s(CARD4_Y + 139),
                },
                self.fonts.body,
                dark,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "不透明度",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 158),
                    right: s(96),
                    bottom: s(CARD4_Y + 176),
                },
                self.fonts.body,
                body_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let opacity_label = format!("{}%", self.draft.overlay_opacity);
            draw_text(
                hdc,
                &opacity_label,
                RECT {
                    left: s(334),
                    top: s(CARD4_Y + 158),
                    right: s(392),
                    bottom: s(CARD4_Y + 176),
                },
                self.fonts.body,
                dark,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "「应用」立即生效并保存，不关闭窗口；「保存并应用」生效后关闭窗口。",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 187),
                    right: w - s(38),
                    bottom: s(CARD4_Y + 202),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "圆角默认随主题：曜夜 22、晴空/极光 12；拖动可自定义 0–25，切换主题会恢复默认。",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 202),
                    right: w - s(38),
                    bottom: s(CARD4_Y + 217),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "不透明度可拖 0–100%：0% 完全透明并自动鼠标穿透，100% 完全不透明。",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 217),
                    right: w - s(38),
                    bottom: s(CARD4_Y + 232),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "声量可视化仅在麦克风开启时以共享模式读取瞬时电平，不录音、不保存。",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 232),
                    right: w - s(38),
                    bottom: s(CARD4_Y + 247),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            draw_text(
                hdc,
                "悬浮窗：左键切换，拖动移动，右键菜单。开启点击穿透后，请用快捷键或托盘操作。",
                RECT {
                    left: s(38),
                    top: s(CARD4_Y + 247),
                    right: w - s(38),
                    bottom: s(CARD4_Y + 264),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Card 5 — startup / exit.
            title("启动与退出", CARD5_Y, hdc);

            // Footer hint: "Apply" applies and persists without closing.
            draw_text(
                hdc,
                "「应用」立即生效并保存，不关闭窗口",
                RECT {
                    left: s(38),
                    top: s(FOOTER_BUTTON_Y),
                    right: s(248),
                    bottom: s(FOOTER_BUTTON_Y + 32),
                },
                self.fonts.hint,
                hint_color,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Footer error line.
            if !self.error.is_empty() {
                draw_text(
                    hdc,
                    &self.error,
                    RECT {
                        left: s(38),
                        top: s(FOOTER_ERROR_Y),
                        right: w - s(38),
                        bottom: s(FOOTER_ERROR_Y + 18),
                    },
                    self.fonts.hint,
                    colorref(0xD9, 0x3F, 0x4C),
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            let _ = body_color;
        }
    }

    fn paint_card(&self, hdc: HDC, x: i32, y: i32, w: i32, h: i32, radius: i32) {
        unsafe {
            let old_brush = SelectObject(hdc, HGDIOBJ(self.brushes.card.0));
            let old_pen = SelectObject(hdc, HGDIOBJ(self.brushes.border.0));
            let _ = RoundRect(hdc, x, y, x + w, y + h, radius, radius);
            let _ = SelectObject(hdc, old_pen);
            let _ = SelectObject(hdc, old_brush);
        }
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ID);
        }
    }
}

fn state_from_snapshot(snapshot: &AudioSnapshot) -> BadgeState {
    if snapshot.error.is_some() || snapshot.muted.is_none() {
        BadgeState::Error
    } else if snapshot.muted == Some(true) {
        BadgeState::Muted
    } else {
        BadgeState::Live
    }
}

fn colorref(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}

#[inline]
fn send_msg(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> LRESULT {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wp)), Some(LPARAM(lp))) }
}

unsafe fn draw_text(
    hdc: HDC,
    text: &str,
    mut rect: RECT,
    font: HFONT,
    color: COLORREF,
    format: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT);
    let mut w = crate::winutil::wide(text);
    w.pop(); // DrawTextW takes an explicit count; omit the NUL
    let _ = DrawTextW(hdc, &mut w, &mut rect, format);
    let _ = SelectObject(hdc, old);
}

fn ensure_class(hinstance: HINSTANCE) -> Result<(), String> {
    if CLASS_REGISTERED.load(Ordering::SeqCst) {
        return Ok(());
    }
    unsafe {
        let class = crate::winutil::wide(CLASS_NAME);
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: crate::tray::load_app_icon().unwrap_or_default(),
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class.as_ptr()),
            hIconSm: crate::tray::load_app_icon().unwrap_or_default(),
        };
        let atom = RegisterClassExW(&wc);
        if atom == 0 {
            let err = windows::Win32::Foundation::GetLastError();
            if err.0 != 1410 {
                return Err(format!("注册设置窗口类失败：{}", err.0));
            }
        }
    }
    CLASS_REGISTERED.store(true, Ordering::SeqCst);
    Ok(())
}

unsafe extern "system" fn hotkey_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    uid: usize,
    refdata: usize,
) -> LRESULT {
    let settings = refdata as *mut Settings;
    if !settings.is_null() {
        let s = &mut *settings;
        match msg {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if s.capturing_hotkey {
                    let _ = s.handle_capture_key(wparam.0 as u32);
                    return LRESULT(0);
                }
            }
            WM_KEYUP | WM_SYSKEYUP if s.capturing_hotkey => return LRESULT(0),
            WM_KILLFOCUS => {
                if s.capturing_hotkey {
                    s.cancel_hotkey_capture();
                }
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(hotkey_subclass_proc), uid);
            }
            _ => {}
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Settings;
            if !ptr.is_null() {
                let s = &mut *ptr;
                let _ = KillTimer(Some(hwnd), TIMER_ID);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(s.controller),
                    WM_APP_SETTINGS_CLOSED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Settings;
            if !ptr.is_null() {
                let s = &*ptr;
                let hdc = HDC(wparam.0 as *mut c_void);
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, colorref(0x1B, 0x22, 0x2E));
                SetBkColor(hdc, colorref(0xFF, 0xFF, 0xFF));
                return LRESULT(s.brushes.white.0 as isize);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_PAINT => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Settings;
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !ptr.is_null() {
                (&mut *ptr).paint(hdc);
            }
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        _ => {}
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Settings;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let s = &mut *ptr;
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as i32;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            if (id == ID_SAVE || id == ID_APPLY_BTN || id == ID_CANCEL) && code == BN_CLICKED {
                if id == ID_CANCEL {
                    if s.capturing_hotkey {
                        s.cancel_hotkey_capture();
                    }
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                if id == ID_APPLY_BTN {
                    // Apply and stay in the settings window so the user can
                    // inspect the live overlay and keep tweaking.
                    s.try_apply();
                    return LRESULT(0);
                }
                let ok = s.try_apply();
                if ok {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            match id {
                ID_HOTKEY_BTN if code == BN_CLICKED => {
                    if s.capturing_hotkey {
                        s.cancel_hotkey_capture();
                    } else {
                        s.begin_hotkey_capture();
                    }
                    return LRESULT(0);
                }
                ID_PREVIEW_BTN if code == BN_CLICKED => {
                    s.collect_draft();
                    // Audition the cue for the action that the hotkey would
                    // perform next.
                    let cue = if (*s.app).visual_state() == BadgeState::Muted {
                        Cue::PreviewUnmuted
                    } else {
                        Cue::PreviewMuted
                    };
                    (*s.app).preview_cue(cue, s.draft.cue_volume);
                    return LRESULT(0);
                }
                ID_RESET_POS_BTN if code == BN_CLICKED => {
                    s.draft.reset_position = true;
                    s.clear_error();
                    return LRESULT(0);
                }
                _ => {
                    s.update_from_control(id, code);
                    return LRESULT(0);
                }
            }
        }
        WM_HSCROLL => {
            if lparam.0 as isize == s.controls.corner_slider.0 as isize {
                s.draft.overlay_corner_radius = s.corner_slider_value();
                s.clear_error();
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if lparam.0 as isize == s.controls.opacity_slider.0 as isize {
                s.draft.overlay_opacity = s.opacity_slider_value();
                s.clear_error();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == TIMER_ID => {
            let state = (*s.app).visual_state();
            if state != s.status_state {
                s.status_state = state;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            if s.capturing_hotkey {
                s.cancel_hotkey_capture();
            }
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            s.on_dpi_changed(wparam, lparam);
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_ID);
            return LRESULT(0);
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// Keep a reference to IsDialogMessageW imported for the message loop in app.rs.
#[allow(dead_code)]
pub(crate) fn dialog_message(
    hwnd: HWND,
    msg: *mut windows::Win32::UI::WindowsAndMessaging::MSG,
) -> bool {
    unsafe { IsDialogMessageW(hwnd, msg).as_bool() }
}
