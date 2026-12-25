//! Optional minimal Win32 layered-window demo: `UpdateLayeredWindow`.
//!
//! This is deliberately separate from `render.rs`: it shows the complete
//! per-pixel-alpha integration path the main app can copy:
//!
//! 1. `WS_POPUP` + `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
//! 2. A top-down 32bpp DIB section (`biHeight = -height`) selected into a memory DC.
//! 3. `renderer.render(state, scale, pulse, hover)` → copy premultiplied BGRA into the DIB.
//! 4. `UpdateLayeredWindow(hwnd, None, &ptDst, &size, Some(memDC), &ptSrc, COLORREF(0),
//!    &BLENDFUNCTION { BlendOp: AC_SRC_OVER, SourceConstantAlpha: 255,
//!                    AlphaFormat: AC_SRC_ALPHA }, ULW_ALPHA)`
//! 5. Left click cycles Muted → Live → Error (with a one-shot pulse animation),
//!    hover brightens, right click / `--seconds` closes. The window never activates.
//!
//! The demo renders only when something changes (state / hover / pulse frame /
//! DPI), which is also how the real overlay should drive it from its own timer.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBRUSH, HDC,
    HGDIOBJ, RGBQUAD,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetSystemMetrics, GetWindowRect, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassExW,
    ShowWindow, TranslateMessage, UnregisterClassW, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    HCURSOR, HICON, IDC_ARROW, MSG, PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WM_DESTROY, WM_LBUTTONUP, WM_QUIT, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::render::{BadgeRenderer, BadgeState, RenderResult, MAX_SCALE, MIN_SCALE};

const PULSE_SECS: f32 = 0.55;
const TICK: Duration = Duration::from_millis(15);

fn next_state(state: BadgeState) -> BadgeState {
    match state {
        BadgeState::Muted => BadgeState::Live,
        BadgeState::Live => BadgeState::Error,
        BadgeState::Error => BadgeState::Muted,
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Top-down 32bpp DIB section + memory DC, reused across frames.
struct DibSurface {
    mem_dc: HDC,
    dib: windows::Win32::Graphics::Gdi::HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl DibSurface {
    fn new(width: u32, height: u32) -> Result<Self, String> {
        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.is_invalid() {
                return Err("CreateCompatibleDC failed".into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    // Negative height => top-down rows, same order as RenderResult.
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD::default()],
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let dib = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(dib) if !bits.is_null() => dib,
                Ok(_) => {
                    let _ = DeleteDC(mem_dc);
                    return Err("CreateDIBSection returned a null pixel pointer".into());
                }
                Err(err) => {
                    let _ = DeleteDC(mem_dc);
                    return Err(format!("CreateDIBSection: {err}"));
                }
            };
            let old = SelectObject(mem_dc, HGDIOBJ(dib.0));
            Ok(Self {
                mem_dc,
                dib,
                old,
                bits: bits as *mut u8,
                width,
                height,
            })
        }
    }

    /// Copy one rendered frame into the DIB and hand it to `UpdateLayeredWindow`.
    fn present(&mut self, hwnd: HWND, frame: &RenderResult, x: i32, y: i32) -> Result<(), String> {
        if frame.width != self.width || frame.height != self.height {
            return Err(format!(
                "DIB is {}x{} but frame is {}x{}",
                self.width, self.height, frame.width, frame.height
            ));
        }
        let len = frame.bgra_premultiplied.len();
        if len != (self.width * self.height * 4) as usize {
            return Err("frame buffer length mismatch".into());
        }
        unsafe {
            // Same layout (BGRA, premultiplied, top-down, tightly packed): plain memcpy.
            ptr::copy_nonoverlapping(frame.bgra_premultiplied.as_ptr(), self.bits, len);

            let pt_dst = POINT { x, y };
            let size = SIZE {
                cx: self.width as i32,
                cy: self.height as i32,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                Some(self.mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .map_err(|err| format!("UpdateLayeredWindow: {err}"))
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(HGDIOBJ(self.dib.0));
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

fn frame_size(scale: f32) -> (u32, u32) {
    (
        (crate::render::LOGICAL_WIDTH * scale).round() as u32,
        (crate::render::LOGICAL_HEIGHT * scale).round() as u32,
    )
}

fn place(hwnd: HWND, scale: f32) -> (i32, i32) {
    unsafe {
        let (w, h) = frame_size(scale);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        // Bottom-centre, clear of the taskbar. Physical pixels (per-monitor DPI aware).
        let x = (sw - w as i32) / 2;
        let y = sh - h as i32 - (120.0 * scale) as i32;
        let _ = hwnd;
        (x, y)
    }
}

/// Run the layered-window demo. `seconds == 0.0` means run until right click.
pub fn run(initial: BadgeState, seconds: f32) -> Result<(), String> {
    unsafe {
        // Per-monitor v2 DPI awareness must be set before creating windows for
        // crisp, correctly sized layers on 125 % / 150 % displays. It may fail
        // with ERROR_ACCESS_DENIED if the host already set awareness — harmless.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let renderer = BadgeRenderer::new().map_err(|e| e.to_string())?;
        let module = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let hinstance = HINSTANCE(module.0);
        let class_name = w!("JustMuteOverlayBadgeDemo");
        let cursor: HCURSOR = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: HICON::default(),
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: class_name,
            hIconSm: HICON::default(),
        };
        if RegisterClassExW(&wc) == 0 {
            return Err("RegisterClassExW failed".into());
        }

        // If anything below fails, unregister the class before returning.
        let result = run_inner(&renderer, initial, seconds, hinstance, class_name);
        let _ = UnregisterClassW(class_name, Some(hinstance));
        result
    }
}

fn run_inner(
    renderer: &BadgeRenderer,
    initial: BadgeState,
    seconds: f32,
    hinstance: HINSTANCE,
    class_name: PCWSTR,
) -> Result<(), String> {
    unsafe {
        let ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("JustMute Overlay Badge Demo"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        let mut dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            dpi = GetDpiForSystem();
        }
        let mut scale = (dpi as f32 / 96.0).clamp(MIN_SCALE, MAX_SCALE);
        let (mut w, mut h) = frame_size(scale);
        let (mut x, mut y) = place(hwnd, scale);

        let mut surface = DibSurface::new(w, h)?;
        let mut state = initial;
        let mut anim: Option<Instant> = None;
        // (state, hover, pulse) of what is currently on screen.
        let mut shown: Option<(BadgeState, bool, f32)> = None;
        let mut frames = 0u32;
        let started = Instant::now();
        let auto_exit = (seconds > 0.0).then(|| Duration::from_secs_f32(seconds));

        println!(
            "window-demo: hwnd=0x{:X} dpi={dpi} scale={scale:.2} layer={w}x{h} at ({x},{y})",
            hwnd.0 as usize
        );
        println!(
            "font: {} | backend: Direct2D + DirectWrite + WIC → UpdateLayeredWindow(ULW_ALPHA)",
            renderer.font_family()
        );
        println!(
            "controls: left-click = cycle Muted → Live → Error; hover = highlight; right-click = close{}",
            match auto_exit {
                Some(d) => format!("; auto-close in {:.1}s", d.as_secs_f32()),
                None => String::new(),
            }
        );

        let mut quit = false;
        while !quit {
            // --- pump messages (only this thread's queue) ---
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    WM_QUIT => {
                        quit = true;
                        break;
                    }
                    WM_LBUTTONUP => {
                        state = next_state(state);
                        anim = Some(Instant::now());
                        println!(
                            "  click -> {} ({} / {})",
                            state.key(),
                            state.title(),
                            state.subtitle()
                        );
                    }
                    WM_RBUTTONUP => {
                        quit = true;
                        break;
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            if quit {
                break;
            }

            // --- hover (hit-test against the layer rectangle; transparent margin
            //     is tiny and harmless for a demo) ---
            let mut cursor_pos = POINT::default();
            let mut rect = RECT::default();
            let hover = GetCursorPos(&mut cursor_pos).is_ok()
                && GetWindowRect(hwnd, &mut rect).is_ok()
                && cursor_pos.x >= rect.left
                && cursor_pos.x < rect.right
                && cursor_pos.y >= rect.top
                && cursor_pos.y < rect.bottom;

            // --- one-shot pulse envelope: 0 -> 1 -> 0 over PULSE_SECS ---
            let pulse = match anim {
                Some(t0) => {
                    let elapsed = t0.elapsed().as_secs_f32();
                    if elapsed >= PULSE_SECS {
                        anim = None;
                        0.0
                    } else {
                        (std::f32::consts::PI * elapsed / PULSE_SECS).sin()
                    }
                }
                None => 0.0,
            };

            // --- DPI change (e.g. dragged to a 150 % monitor): re-render at the
            //     new factor and rebuild the DIB. Minimal handling for the demo;
            //     the main app should also handle WM_DPICHANGED for repositioning. ---
            let new_dpi = GetDpiForWindow(hwnd);
            if new_dpi != 0 && new_dpi != dpi {
                dpi = new_dpi;
                let new_scale = (dpi as f32 / 96.0).clamp(MIN_SCALE, MAX_SCALE);
                if (new_scale - scale).abs() > f32::EPSILON {
                    scale = new_scale;
                    (w, h) = frame_size(scale);
                    (x, y) = place(hwnd, scale);
                    surface = DibSurface::new(w, h)?;
                    shown = None;
                    println!("  dpi -> {dpi}, scale {scale:.2}, layer {w}x{h} at ({x},{y})");
                }
            }

            // --- render + present only when something changed ---
            let dirty = match shown {
                Some((s, hv, p)) => s != state || hv != hover || p != pulse,
                None => true,
            };
            if dirty {
                let frame = renderer
                    .render(state, scale, pulse, hover)
                    .map_err(|e| format!("render: {e}"))?;
                surface.present(hwnd, &frame, x, y)?;
                if shown.is_none() {
                    // First frame is on the layer: show without activating/stealing focus.
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                shown = Some((state, hover, pulse));
                frames += 1;
            }

            if let Some(limit) = auto_exit {
                if started.elapsed() >= limit {
                    quit = true;
                }
            }
            std::thread::sleep(TICK);
        }

        println!("window-demo: presented {frames} frame(s); closing");
        let _ = DestroyWindow(hwnd);
        Ok(())
    }
}
