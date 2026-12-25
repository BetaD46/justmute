//! The always-on-top microphone status badge.
//!
//! A borderless, per-pixel-alpha layered window (`WS_EX_LAYERED` +
//! `UpdateLayeredWindow`). It never activates (`WS_EX_NOACTIVATE`), never shows
//! up in Alt+Tab (`WS_EX_TOOLWINDOW`), and can be made click-through.
//! Left-click toggles mute, dragging moves it, right-click opens the same menu
//! as the tray icon.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HDC, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW, KillTimer,
    LoadCursorW, RegisterClassExW, SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, GWL_EXSTYLE, HCURSOR,
    HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IDC_HAND, IDC_SIZEALL, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_CAPTURECHANGED,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::Config;
use crate::render::{BadgeRenderer, BadgeState, LevelVisualization, OverlayTheme, RenderResult};
use crate::winutil::{
    dpi_for_window, monitor_work_area_at, save_window_rect, scale, signed_hi_word, signed_lo_word,
    wide,
};

const CLASS_NAME: &str = "JustMute.OverlayWindow";
const ANIM_TIMER_ID: usize = 0x4A4F; // "JO"
const ANIM_MS: u64 = 420;
/// Time constants for the input-level envelope follower, in seconds.
const LEVEL_ATTACK_TAU: f32 = 0.028;
const LEVEL_RELEASE_TAU: f32 = 0.140;
const DEFAULT_MARGIN_DIP: i32 = 20;
const NCHITTEST_ALPHA_THRESHOLD: u8 = 24;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Posted to the controller window when the badge is clicked (not dragged).
pub const WM_APP_OVERLAY_TOGGLE: u32 = WM_APP + 0x20;
/// Posted to the controller window on right-click (show the tray menu).
pub const WM_APP_OVERLAY_MENU: u32 = WM_APP + 0x21;
/// Posted after a drag; the controller saves the new position.
pub const WM_APP_OVERLAY_MOVED: u32 = WM_APP + 0x22;

static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

struct DragState {
    cursor_origin: POINT,
    window_origin: (i32, i32),
    moved: bool,
}

struct Surface {
    hdc: HDC,
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut c_void,
    width: i32,
    height: i32,
}

impl Surface {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        unsafe {
            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return Err("CreateCompatibleDC 失败".into());
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB, matching the renderer
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(hdc);
                    return Err(format!("CreateDIBSection 失败：{e}"));
                }
            };
            let old_bitmap = SelectObject(hdc, HGDIOBJ(bitmap.0));
            Ok(Self {
                hdc,
                bitmap,
                old_bitmap,
                bits,
                width,
                height,
            })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.hdc, self.old_bitmap);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.hdc);
        }
    }
}

pub struct Overlay {
    hwnd: HWND,
    controller: HWND,
    renderer: BadgeRenderer,
    state: BadgeState,
    theme: OverlayTheme,
    /// Effective pillow corner radius in DIPs (theme default or user override).
    corner_radius: f32,
    level_style: LevelVisualization,
    /// Smoothed display level, 0..=1, fed to the renderer.
    level: f32,
    last_level_at: Instant,
    dpi: u32,
    size: (i32, i32),
    opacity: f32,
    interactive: bool,
    enabled: bool,
    visible: bool,
    hover: bool,
    tracking_mouse: bool,
    dragging: Option<DragState>,
    pulse_start: Option<Instant>,
    anim_timer_on: bool,
    pixels: Vec<u8>,
    surface: Option<Surface>,
    hand_cursor: HCURSOR,
    drag_cursor: HCURSOR,
}

impl Overlay {
    pub fn new(controller: HWND, renderer: BadgeRenderer) -> Result<Self, String> {
        unsafe {
            let hmodule = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
            let hinstance = HINSTANCE(hmodule.0);
            ensure_class(hinstance)?;
            let class = wide(CLASS_NAME);
            let title = wide("JustMute Status");
            let ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(
                ex_style,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance),
                None,
            )
            .map_err(|e| format!("创建悬浮窗失败：{e}"))?;
            let hand = LoadCursorW(None, IDC_HAND).unwrap_or_default();
            let drag = LoadCursorW(None, IDC_SIZEALL).unwrap_or_default();
            Ok(Self {
                hwnd,
                controller,
                renderer,
                state: BadgeState::Live,
                theme: OverlayTheme::Midnight,
                corner_radius: OverlayTheme::Midnight.body_radius(),
                level_style: LevelVisualization::Both,
                level: 0.0,
                last_level_at: Instant::now(),
                dpi: dpi_for_window(hwnd).max(96),
                size: (1, 1),
                opacity: 0.94,
                interactive: true,
                enabled: false,
                visible: false,
                hover: false,
                tracking_mouse: false,
                dragging: None,
                pulse_start: None,
                anim_timer_on: false,
                pixels: Vec::new(),
                surface: None,
                hand_cursor: hand,
                drag_cursor: drag,
            })
        }
    }

    /// Set the window's user-data pointer. Call after boxing `Overlay` so the
    /// address is stable.
    pub unsafe fn attach(&mut self) {
        SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, self as *mut Self as isize);
    }

    pub fn position(&self) -> (i32, i32) {
        let (x, y, _, _) = save_window_rect(self.hwnd);
        (x, y)
    }

    pub fn initialize(&mut self, cfg: &Config, state: BadgeState) -> Result<(), String> {
        self.state = state;
        self.theme = cfg.overlay_theme;
        self.corner_radius = cfg.effective_overlay_corner_radius() as f32;
        self.level_style = cfg.overlay_level_visualization;
        self.level = 0.0;
        self.last_level_at = Instant::now();
        self.enabled = cfg.overlay_enabled;
        self.opacity = cfg.overlay_opacity as f32 / 100.0;
        self.interactive = !cfg.overlay_click_through;
        self.dpi = dpi_for_window(self.hwnd).max(96);
        self.apply_interactive_style();
        let img = self.render_frame(0.0)?;
        let w = img.width as i32;
        let h = img.height as i32;
        self.size = (w, h);
        let (x, y) = match (cfg.overlay_x, cfg.overlay_y) {
            (Some(x), Some(y)) => clamp_position(x, y, w, h),
            _ => default_position(w, h, self.dpi),
        };
        self.store_and_present(&img, Some((x, y)))?;
        if self.enabled {
            self.show_no_activate();
            self.ensure_topmost();
        }
        Ok(())
    }

    /// Set the overlaid badge's opacity, in percent. `0` is a valid value and
    /// produces a completely transparent window. At 0 % the badge also passes
    /// mouse input through so an invisible overlay cannot swallow clicks; the
    /// user's click-through preference is preserved and normal interaction
    /// resumes as soon as the opacity is raised again.
    pub fn set_opacity(&mut self, opacity: u8) {
        let value = (opacity.min(100) as f32) / 100.0;
        if (value - self.opacity).abs() < f32::EPSILON {
            return;
        }
        self.opacity = value;
        if self.opacity <= 0.0 {
            self.finish_drag(false);
            self.hover = false;
            self.tracking_mouse = false;
        }
        if self.visible {
            if let Some(surface) = &self.surface {
                let _ = self.present_existing(surface);
            }
        }
    }

    /// Whether the badge should react to the mouse right now. Independently of
    /// the click-through preference, a fully transparent badge is not a target.
    fn effectively_interactive(&self) -> bool {
        self.interactive && self.opacity > 0.0
    }

    pub fn set_interactive(&mut self, interactive: bool) {
        if interactive == self.interactive {
            return;
        }
        self.interactive = interactive;
        if !interactive {
            self.finish_drag(false);
            self.hover = false;
        }
        self.apply_interactive_style();
        if self.visible {
            let _ = self.redraw();
            self.ensure_topmost();
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled == self.enabled && enabled == self.visible {
            return;
        }
        self.enabled = enabled;
        if enabled {
            self.level = 0.0;
            self.last_level_at = Instant::now();
            if self.size.0 <= 1 {
                let _ = self.redraw();
            }
            self.show_no_activate();
            let _ = self.redraw();
            self.ensure_topmost();
        } else {
            self.finish_drag(false);
            self.stop_animation();
            self.hover = false;
            self.level = 0.0;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    pub fn set_state(&mut self, state: BadgeState) {
        if state == self.state {
            return;
        }
        self.state = state;
        if state != BadgeState::Live {
            // Muted / unavailable must never leave a stale loudness halo on
            // screen; drop the level immediately rather than letting it decay.
            self.level = 0.0;
            self.last_level_at = Instant::now();
        }
        if self.enabled {
            self.start_pulse();
        }
    }

    /// Switch the appearance without touching the window position or size.
    pub fn set_theme(&mut self, theme: OverlayTheme) {
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        if self.enabled && self.visible {
            let _ = self.redraw();
        }
    }

    /// Adjust the pill's corner radius without changing its size or position.
    /// The renderer clamps the value to its supported range and re-clips the
    /// loudness fill to the new shape on the same frame.
    pub fn set_corner_radius(&mut self, corner_radius: f32) {
        let next = if corner_radius.is_finite() {
            corner_radius.clamp(
                crate::render::MIN_CORNER_RADIUS,
                crate::render::MAX_CORNER_RADIUS,
            )
        } else {
            self.theme.body_radius()
        };
        if (next - self.corner_radius).abs() < f32::EPSILON {
            return;
        }
        self.corner_radius = next;
        if self.enabled && self.visible {
            let _ = self.redraw();
        }
    }

    /// Switch how loudness is visualised. Turning it off clears the level so
    /// the next frame is exactly the original badge (or the pure theme).
    pub fn set_level_style(&mut self, style: LevelVisualization) {
        if style == self.level_style {
            return;
        }
        self.level_style = style;
        if style == LevelVisualization::Off {
            self.level = 0.0;
            self.last_level_at = Instant::now();
        }
        if self.enabled && self.visible {
            let _ = self.redraw();
        }
    }

    /// Feed a new normalised target level (typically polled at ~30 Hz). The
    /// envelope rises quickly and decays gently so speech remains legible
    /// without jitter. Only meaningful while the badge is visible.
    pub fn set_level(&mut self, target: f32) {
        let target = if target.is_finite() {
            target.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !self.enabled || !self.visible || self.level_style == LevelVisualization::Off {
            self.level = 0.0;
            self.last_level_at = Instant::now();
            return;
        }
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_level_at)
            .as_secs_f32()
            .clamp(0.0, 0.25);
        self.last_level_at = now;
        let tau = if target > self.level {
            LEVEL_ATTACK_TAU
        } else {
            LEVEL_RELEASE_TAU
        };
        let alpha = 1.0 - (-dt / tau).exp();
        let mut next = self.level + (target - self.level) * alpha;
        if target <= 0.0 && next < 0.003 {
            next = 0.0;
        }
        let changed = (next - self.level).abs() >= 0.0015 || (next == 0.0 && self.level != 0.0);
        self.level = next.clamp(0.0, 1.0);
        if changed {
            let _ = self.redraw();
        }
    }

    /// Reset to the default bottom-right corner of the primary work area.
    pub fn reset_position(&mut self) -> (i32, i32) {
        let w = self.size.0.max(1);
        let h = self.size.1.max(1);
        let (x, y) = default_position(w, h, self.dpi);
        self.move_window(x, y);
        (x, y)
    }

    pub fn ensure_topmost(&mut self) {
        if self.enabled && self.visible {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn destroy(&mut self) {
        self.stop_animation();
        self.surface = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    // ---- rendering / presentation --------------------------------------

    fn scale(&self) -> f32 {
        (self.dpi as f32 / 96.0).clamp(1.0, 4.0)
    }

    fn render_frame(&self, pulse: f32) -> Result<RenderResult, String> {
        self.renderer
            .render_scene(
                self.state,
                self.scale(),
                pulse,
                self.hover && self.effectively_interactive(),
                self.theme,
                self.corner_radius,
                self.level,
                self.level_style,
            )
            .map_err(|e| e.to_string())
    }

    fn redraw(&mut self) -> Result<(), String> {
        if !self.enabled && !self.visible {
            return Ok(());
        }
        let pulse = self.current_pulse();
        let img = self.render_frame(pulse)?;
        let current_size = (img.width as i32, img.height as i32);
        let reposition = if current_size != self.size {
            let (x, y, _, _) = save_window_rect(self.hwnd);
            Some(clamp_position(x, y, current_size.0, current_size.1))
        } else {
            None
        };
        if reposition.is_some() {
            self.size = current_size;
        }
        self.store_and_present(&img, reposition)
    }

    fn store_and_present(
        &mut self,
        img: &RenderResult,
        reposition: Option<(i32, i32)>,
    ) -> Result<(), String> {
        let w = img.width as i32;
        let h = img.height as i32;
        if self.surface.as_ref().map(|s| (s.width, s.height)) != Some((w, h)) {
            self.surface = Some(Surface::new(w, h)?);
        }
        let surface = self
            .surface
            .as_ref()
            .ok_or_else(|| "没有可用的绘图表面".to_string())?;
        let expected = (w as usize) * (h as usize) * 4;
        if img.bgra_premultiplied.len() != expected {
            return Err(format!(
                "渲染结果大小不匹配：{} != {expected}",
                img.bgra_premultiplied.len()
            ));
        }
        unsafe {
            ptr::copy_nonoverlapping(
                img.bgra_premultiplied.as_ptr(),
                surface.bits as *mut u8,
                expected,
            );
        }
        self.pixels.clear();
        self.pixels.extend_from_slice(&img.bgra_premultiplied);
        self.size = (w, h);

        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (self.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size_value = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let dst = reposition.map(|(x, y)| POINT { x, y });
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                dst.as_ref().map(|p| p as *const POINT),
                Some(&size_value as *const SIZE),
                Some(surface.hdc),
                Some(&src as *const POINT),
                COLORREF(0),
                Some(&blend as *const BLENDFUNCTION),
                ULW_ALPHA,
            )
            .map_err(|e| format!("UpdateLayeredWindow 失败：{e}"))?;
        }
        Ok(())
    }

    fn present_existing(&self, surface: &Surface) -> Result<(), String> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (self.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                None,
                None,
                Some(surface.hdc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .map_err(|e| format!("UpdateLayeredWindow 失败：{e}"))?;
        }
        Ok(())
    }

    fn apply_interactive_style(&self) {
        unsafe {
            let mut ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            if self.interactive {
                ex &= !WS_EX_TRANSPARENT.0;
            } else {
                ex |= WS_EX_TRANSPARENT.0;
            }
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex as isize);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    fn show_no_activate(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.visible = true;
    }

    fn move_window(&mut self, x: i32, y: i32) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn alpha_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.size.0 || y >= self.size.1 {
            return 0;
        }
        let idx = ((y as usize) * (self.size.0 as usize) + (x as usize)) * 4 + 3;
        self.pixels.get(idx).copied().unwrap_or(0)
    }

    // ---- animation ------------------------------------------------------

    fn current_pulse(&self) -> f32 {
        let Some(start) = self.pulse_start else {
            return 0.0;
        };
        let t = start.elapsed().as_secs_f32() / (ANIM_MS as f32 / 1000.0);
        if t >= 1.0 {
            0.0
        } else {
            (std::f32::consts::PI * t).sin().max(0.0)
        }
    }

    fn start_pulse(&mut self) {
        self.pulse_start = Some(Instant::now());
        if !self.anim_timer_on {
            unsafe {
                SetTimer(Some(self.hwnd), ANIM_TIMER_ID, 16, None);
            }
            self.anim_timer_on = true;
        }
        let _ = self.redraw();
    }

    fn stop_animation(&mut self) {
        self.pulse_start = None;
        if self.anim_timer_on {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), ANIM_TIMER_ID);
            }
            self.anim_timer_on = false;
        }
    }

    fn on_anim_tick(&mut self) {
        let Some(start) = self.pulse_start else {
            self.stop_animation();
            return;
        };
        if start.elapsed() >= Duration::from_millis(ANIM_MS) {
            self.stop_animation();
            let _ = self.redraw();
        } else {
            let _ = self.redraw();
        }
    }

    // ---- mouse / window events -----------------------------------------

    fn on_mouse_move(&mut self) {
        if let Some(drag) = self.dragging.as_mut() {
            let mut cursor = POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_err() {
                return;
            }
            let dx = cursor.x - drag.cursor_origin.x;
            let dy = cursor.y - drag.cursor_origin.y;
            if !drag.moved && (dx.abs() > 3 || dy.abs() > 3) {
                drag.moved = true;
            }
            if drag.moved {
                let nx = drag.window_origin.0 + dx;
                let ny = drag.window_origin.1 + dy;
                let (cx, cy) = clamp_position(nx, ny, self.size.0, self.size.1);
                self.move_window(cx, cy);
            }
            return;
        }
        if !self.effectively_interactive() {
            return;
        }
        if !self.hover {
            self.hover = true;
            let _ = self.redraw();
        }
        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking_mouse = true;
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        if self.dragging.is_none() && self.hover {
            self.hover = false;
            let _ = self.redraw();
        }
    }

    fn on_left_down(&mut self) {
        if !self.effectively_interactive() || self.dragging.is_some() {
            return;
        }
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return;
        }
        let (wx, wy, _, _) = save_window_rect(self.hwnd);
        unsafe {
            SetCapture(self.hwnd);
        }
        self.dragging = Some(DragState {
            cursor_origin: cursor,
            window_origin: (wx, wy),
            moved: false,
        });
    }

    fn on_left_up(&mut self) {
        let Some(drag) = self.dragging.take() else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
        }
        if drag.moved {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.controller),
                    WM_APP_OVERLAY_MOVED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        } else {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.controller),
                    WM_APP_OVERLAY_TOGGLE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn finish_drag(&mut self, notify: bool) {
        let Some(drag) = self.dragging.take() else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
        }
        if notify && drag.moved {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.controller),
                    WM_APP_OVERLAY_MOVED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn on_right_up(&mut self) {
        if !self.effectively_interactive() {
            return;
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(self.controller),
                WM_APP_OVERLAY_MENU,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn on_hit_test(&self, lparam: LPARAM) -> LRESULT {
        if !self.effectively_interactive() {
            return LRESULT(HTTRANSPARENT as isize);
        }
        if self.dragging.is_some() {
            return LRESULT(HTCLIENT as isize);
        }
        let sx = signed_lo_word(lparam.0);
        let sy = signed_hi_word(lparam.0);
        let (wx, wy, _, _) = save_window_rect(self.hwnd);
        let alpha = self.alpha_at(sx - wx, sy - wy);
        if alpha >= NCHITTEST_ALPHA_THRESHOLD {
            LRESULT(HTCLIENT as isize)
        } else {
            LRESULT(HTTRANSPARENT as isize)
        }
    }

    fn on_dpi_changed(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let new_dpi = (((wparam.0 >> 16) & 0xffff) as u32).max(96);
        let suggested = unsafe { *(lparam.0 as *const RECT) };
        self.dpi = new_dpi;
        match self.render_frame(0.0) {
            Ok(img) => {
                let w = img.width as i32;
                let h = img.height as i32;
                let (x, y) = clamp_position(suggested.left, suggested.top, w, h);
                self.size = (w, h);
                if let Err(e) = self.store_and_present(&img, Some((x, y))) {
                    crate::logging::warn(&e);
                }
            }
            Err(e) => crate::logging::warn(&format!("DPI 变化后渲染失败：{e}")),
        }
        self.hover = false;
        self.tracking_mouse = false;
    }

    fn on_display_change(&mut self) {
        let (x, y, _, _) = save_window_rect(self.hwnd);
        let (nx, ny) = clamp_position(x, y, self.size.0.max(1), self.size.1.max(1));
        self.move_window(nx, ny);
        let _ = self.redraw();
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.stop_animation();
    }
}

fn ensure_class(hinstance: HINSTANCE) -> Result<(), String> {
    if CLASS_REGISTERED.load(Ordering::SeqCst) {
        return Ok(());
    }
    unsafe {
        let cursor = LoadCursorW(None, IDC_HAND).unwrap_or_default();
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON::default(),
            hCursor: cursor,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class.as_ptr()),
            hIconSm: windows::Win32::UI::WindowsAndMessaging::HICON::default(),
        };
        let atom = RegisterClassExW(&wc);
        if atom == 0 {
            let err = windows::Win32::Foundation::GetLastError();
            if err.0 != 1410 {
                // 1410 = ERROR_CLASS_ALREADY_EXISTS
                return Err(format!("RegisterClassExW(overlay) 失败：{}", err.0));
            }
        }
    }
    CLASS_REGISTERED.store(true, Ordering::SeqCst);
    Ok(())
}

fn default_position(w: i32, h: i32, dpi: u32) -> (i32, i32) {
    let work = monitor_work_area_at(0, 0);
    let margin = scale(DEFAULT_MARGIN_DIP, dpi);
    let x = (work.right - w - margin).max(work.left);
    let y = (work.bottom - h - margin).max(work.top);
    (x, y)
}

fn clamp_position(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let work = monitor_work_area_at(x + w / 2, y + h / 2);
    let max_x = (work.right - w).max(work.left);
    let max_y = (work.bottom - h).max(work.top);
    (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        // Only these touch the Rust state. Everything else goes straight to
        // DefWindowProc so re-entrant messages never alias the Overlay.
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSELEAVE
        | WM_CAPTURECHANGED | WM_NCHITTEST | WM_SETCURSOR | WM_TIMER | WM_DPICHANGED
        | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {}
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Overlay;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let overlay = &mut *ptr;
    match msg {
        WM_MOUSEMOVE => {
            overlay.on_mouse_move();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            overlay.on_left_down();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            overlay.on_left_up();
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            overlay.on_right_up();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            overlay.on_mouse_leave();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            overlay.finish_drag(false);
            overlay.hover = false;
            overlay.tracking_mouse = false;
            LRESULT(0)
        }
        WM_NCHITTEST => overlay.on_hit_test(lparam),
        WM_SETCURSOR => {
            if overlay.effectively_interactive() {
                let cursor = if overlay.dragging.is_some() {
                    overlay.drag_cursor
                } else {
                    overlay.hand_cursor
                };
                SetCursor(Some(cursor));
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TIMER => {
            if wparam.0 == ANIM_TIMER_ID {
                overlay.on_anim_tick();
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            overlay.on_dpi_changed(wparam, lparam);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            overlay.on_display_change();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
