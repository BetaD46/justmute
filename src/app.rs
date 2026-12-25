//! Application orchestration: controller window, message loop, tray menu,
//! hotkey handling, audio state synchronization and settings integration.

use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_CANCELLED, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Security::{GetTokenInformation, TokenIntegrityLevel, TOKEN_QUERY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, TerminateProcess};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    KillTimer, LoadCursorW, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, SetTimer, SetWindowLongPtrW,
    TrackPopupMenuEx, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW,
    MB_DEFBUTTON1, MB_ICONWARNING, MB_OK, MB_YESNO, MF_CHECKED, MF_DISABLED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_ENDSESSION, WM_HOTKEY, WM_LBUTTONUP,
    WM_NCDESTROY, WM_NULL, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};

use crate::audio::{input_level_from_peak, AudioController, AudioSnapshot, CaptureDeviceInfo};
use crate::config::{self, Config};
use crate::hotkey::{Hotkey, HOTKEY_ID};
use crate::overlay::{Overlay, WM_APP_OVERLAY_MENU, WM_APP_OVERLAY_MOVED, WM_APP_OVERLAY_TOGGLE};
use crate::render::{BadgeRenderer, BadgeState, LevelVisualization};
use crate::settings::{Settings, SettingsDraft};
use crate::sound::{Cue, SoundPlayer};
use crate::tray::{self, Tray, TrayVisual};
use crate::winutil::wide;

pub(crate) const CONTROLLER_CLASS: &str = "JustMute.ControllerWindow";
const POLL_TIMER_ID: usize = 0x4A41; // "JA"
const POLL_INTERVAL_MS: u32 = 450;
const LEVEL_TIMER_ID: usize = 0x4A4C; // "JL"
/// ~30 Hz envelope polling: smoother than the state poll, still negligible
/// CPU. The renderer's attack/release filter smooths individual samples.
const LEVEL_INTERVAL_MS: u32 = 33;

const CMD_TOGGLE: u32 = 0x1001;
const CMD_TOGGLE_OVERLAY: u32 = 0x1002;
const CMD_TOGGLE_CLICKTHROUGH: u32 = 0x1003;
const CMD_TOGGLE_CUES: u32 = 0x1004;
const CMD_TOGGLE_AUTOSTART: u32 = 0x1005;
const CMD_SETTINGS: u32 = 0x1006;
const CMD_EXIT: u32 = 0x1007;

/// Private message posted to the controller after the settings window has
/// been destroyed.
pub(crate) const WM_APP_SETTINGS_CLOSED: u32 = WM_APP + 0x30;

struct TransientError {
    message: String,
    until: Instant,
}

pub struct App {
    pub(crate) hwnd: HWND,
    pub(crate) config: Config,
    pub(crate) audio: AudioController,
    pub(crate) last_snapshot: AudioSnapshot,
    overlay: Box<Overlay>,
    tray: Tray,
    sound: SoundPlayer,
    hotkey_registered: bool,
    pub(crate) hotkey_capture_active: bool,
    pub(crate) settings: Option<Box<Settings>>,
    transient_error: Option<TransientError>,
    taskbar_created_msg: u32,
    show_settings_msg: u32,
    startup_hotkey_error: Option<String>,
    poll_count: u64,
    level_timer_on: bool,
    shutting_down: bool,
    tray_error: Option<u32>,
}

impl App {
    fn new(hwnd: HWND, config: Config) -> Result<Box<Self>, String> {
        let mut audio = AudioController::new(config.mute_device.clone())?;
        let snapshot = audio.refresh();
        let renderer = BadgeRenderer::new().map_err(|e| format!("无法初始化悬浮窗渲染器：{e}"))?;
        let mut overlay = Box::new(Overlay::new(hwnd, renderer)?);
        unsafe {
            overlay.attach();
        }
        let tray = Tray::new(hwnd);
        let sound = SoundPlayer::new();
        let taskbar_created_msg = unsafe {
            let name = wide("TaskbarCreated");
            RegisterWindowMessageW(PCWSTR(name.as_ptr()))
        };
        let show_settings_msg = unsafe {
            let name = wide("JustMute.ShowSettings");
            RegisterWindowMessageW(PCWSTR(name.as_ptr()))
        };
        // An elevated tray instance must still receive the settings/toggle/quit
        // broadcast from a later ordinary-permission launch. By default UIPI
        // drops registered messages sent from a lower to a higher integrity
        // window; explicitly allow this one.
        if show_settings_msg != 0 {
            // A lower-integrity instance may get ERROR_ACCESS_DENIED here; that
            // is harmless (it does not need to receive cross-integrity
            // messages, only the elevated tray instance does).
            let _ =
                unsafe { ChangeWindowMessageFilterEx(hwnd, show_settings_msg, MSGFLT_ALLOW, None) };
        }
        let app = Box::new(Self {
            hwnd,
            config,
            audio,
            last_snapshot: snapshot,
            overlay,
            tray,
            sound,
            hotkey_registered: false,
            hotkey_capture_active: false,
            settings: None,
            transient_error: None,
            taskbar_created_msg,
            show_settings_msg,
            startup_hotkey_error: None,
            poll_count: 0,
            level_timer_on: false,
            shutting_down: false,
            tray_error: None,
        });
        Ok(app)
    }

    fn initialize(&mut self, show_settings: bool, allow_elevation_prompt: bool) {
        let state = self.visual_state();
        if let Err(e) = self.overlay.initialize(&self.config, state) {
            crate::logging::warn(&format!("悬浮窗初始化失败：{e}"));
        }

        match self.config.hotkey.register(self.hwnd) {
            Ok(()) => {
                self.hotkey_registered = true;
                crate::logging::info(&format!("全局快捷键已注册：{}", self.config.hotkey.label()));
            }
            Err(e) => {
                self.hotkey_registered = false;
                self.startup_hotkey_error = Some(e.clone());
                crate::logging::warn(&e);
            }
        }

        let effective = config::sync_autostart(self.config.start_on_login);
        if effective != self.config.start_on_login {
            self.config.start_on_login = effective;
            let _ = config::save(&self.config);
        }

        self.attempt_tray_add();
        self.sync_ui();

        unsafe {
            SetTimer(Some(self.hwnd), POLL_TIMER_ID, POLL_INTERVAL_MS, None);
        }
        self.sync_level_timer();
        self.poll_count = 0;
        crate::logging::info(&format!(
            "JustMute 已启动：设备={:?} muted={:?} overlay_enabled={} opacity={} theme={} corner_radius={} level_visualization={}",
            self.last_snapshot.device_name,
            self.last_snapshot.muted,
            self.config.overlay_enabled,
            self.config.overlay_opacity,
            self.config.overlay_theme.key(),
            self.config.effective_overlay_corner_radius(),
            self.config.overlay_level_visualization.key()
        ));

        if show_settings {
            self.open_settings();
        }
        if let Some(error) = self.startup_hotkey_error.clone() {
            self.tray.show_balloon("快捷键注册失败", &error, true);
        }
        if allow_elevation_prompt && self.tray_error == Some(5) && !self.shutting_down {
            if current_integrity_rid().unwrap_or(0) <= 0x1000 {
                self.show_low_integrity_guidance();
            } else {
                self.prompt_elevation();
            }
        }
    }

    /// A Low-integrity process could not elevate its own file in our tests
    /// (the Low mandatory label came with the workspace). Point the user at
    /// the two working remedies instead of offering a relaunch that may fail.
    fn show_low_integrity_guidance(&mut self) {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "JustMute.exe".into());
        let installed = std::env::var("LOCALAPPDATA")
            .map(|p| {
                std::path::PathBuf::from(p)
                    .join("Programs")
                    .join("JustMute")
                    .join("JustMute.exe")
                    .to_string_lossy()
                    .to_string()
            })
            .unwrap_or_else(|_| "%LOCALAPPDATA%\\Programs\\JustMute\\JustMute.exe".into());
        let message = format!(
            "JustMute 当前运行在低完整性级别，无法向管理员权限的 Windows 任务栏注册图标。\n\n这个 exe 带有 Low 完整性标签：\n{exe}\n\n请任选一种方式：\n1. 运行安装在普通位置的副本：\n{installed}\n\n2. 在管理员 PowerShell 中执行：\nicacls \"{exe}\" /setintegritylevel High\n然后重新打开 JustMute；或运行 scripts\\build.ps1（会自动修复构建产物的标签）。\n\n悬浮窗、快捷键和静音功能不受影响。"
        );
        let caption = "JustMute — 托盘图标需要更高权限";
        let owner = self
            .settings
            .as_ref()
            .map(|s| s.hwnd())
            .unwrap_or(self.hwnd);
        let message_w = wide(&message);
        let caption_w = wide(caption);
        unsafe {
            MessageBoxW(
                Some(owner),
                PCWSTR(message_w.as_ptr()),
                PCWSTR(caption_w.as_ptr()),
                MB_OK | MB_ICONWARNING,
            );
        }
    }

    /// Record the outcome of the most recent `Shell_NotifyIconW(NIM_ADD)`
    /// attempt. We do not retry in a loop: repeated failures flood the log and
    /// cannot fix a permission mismatch. A retry happens only when Explorer
    /// (re)creates the taskbar (`TaskbarCreated`).
    fn apply_tray_result(&mut self, ok: bool, previous_error: Option<u32>) {
        if ok {
            crate::logging::info("托盘图标已添加");
            self.tray_error = None;
            return;
        }
        let code = self.tray.last_error();
        if previous_error != Some(code) {
            crate::logging::warn(&format!(
                "Shell_NotifyIconW(NIM_ADD) 失败（错误 {code}）；不再自动重试，任务栏重建时会再次尝试"
            ));
            if code == 5 {
                crate::logging::warn(
                    "托盘注册被拒绝：当前进程权限低于任务栏。请以管理员身份重新运行 JustMute。",
                );
            }
        }
        self.tray_error = Some(code);
    }

    fn attempt_tray_add(&mut self) {
        let previous = self.tray_error;
        let ok = self.tray.add();
        self.apply_tray_result(ok, previous);
    }

    fn tray_warning(&self) -> Option<String> {
        if self.tray.is_added() {
            return None;
        }
        let code = self.tray_error?;
        Some(match code {
            5 => "托盘图标未显示：权限低于任务栏；请以管理员身份重新运行。".to_string(),
            other => format!("托盘图标未显示（错误 {other}）；快捷键和悬浮窗仍可使用。"),
        })
    }

    fn prompt_elevation(&mut self) {
        if self.shutting_down {
            return;
        }
        let message = "JustMute 无法显示托盘图标。\n\n当前 JustMute 以普通权限运行，而 Windows 任务栏以管理员权限运行；Windows 不允许低权限程序向任务栏注册图标。\n\n是否以管理员身份重新启动 JustMute？\n当前设置会保留，并会弹出用户账户控制提示。";
        let caption = "JustMute — 托盘图标需要管理员权限";
        let owner = self
            .settings
            .as_ref()
            .map(|s| s.hwnd())
            .unwrap_or(self.hwnd);
        let message_w = wide(message);
        let caption_w = wide(caption);
        let result = unsafe {
            MessageBoxW(
                Some(owner),
                PCWSTR(message_w.as_ptr()),
                PCWSTR(caption_w.as_ptr()),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON1,
            )
        };
        if result.0 == 6 {
            // IDYES
            crate::logging::info("用户同意以管理员身份重新启动 JustMute");
            // Free the global hotkey before the replacement process starts so
            // it can register the same chord during the brief handoff overlap.
            let released_hotkey = self.hotkey_registered;
            if released_hotkey {
                self.config.hotkey.unregister(self.hwnd);
                self.hotkey_registered = false;
            }
            match self.relaunch_elevated() {
                Ok(()) => {
                    // Keep an owned mute in place; the elevated process adopts it.
                    self.shutdown(false);
                }
                Err(error) => {
                    crate::logging::warn(&format!("以管理员身份重新启动失败：{error}"));
                    if released_hotkey && !self.hotkey_registered {
                        match self.config.hotkey.register(self.hwnd) {
                            Ok(()) => self.hotkey_registered = true,
                            Err(e) => crate::logging::warn(&format!("重新注册快捷键失败：{e}")),
                        }
                    }
                    if let Some(settings) = self.settings.as_mut() {
                        settings.show_warning(&format!("以管理员身份重启失败：{error}"));
                    }
                }
            }
        } else {
            crate::logging::info("用户选择暂不以管理员身份重新启动 JustMute");
        }
    }

    fn relaunch_elevated(&mut self) -> Result<(), String> {
        let current = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
        // Files inside the development workspace may carry a Low mandatory
        // integrity label (for example in sandboxed terminal environments).
        // Re-launching that path cannot produce a tray-capable process. If a
        // normal installed copy exists (without the label), elevate that one.
        let mut exe = current.to_string_lossy().to_string();
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.is_empty() {
                let installed = std::path::PathBuf::from(local)
                    .join("Programs")
                    .join("JustMute")
                    .join("JustMute.exe");
                if installed.is_file() && !installed.to_string_lossy().eq_ignore_ascii_case(&exe) {
                    exe = installed.to_string_lossy().to_string();
                }
            }
        }
        let mut parameters = String::from("--elevated-restart");
        if self.audio.owns_mute() {
            parameters.push_str(" --adopt-mute");
        }
        let verb_w = wide("runas");
        let exe_w = wide(&exe);
        let params_w = wide(&parameters);
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.hwnd = self
            .settings
            .as_ref()
            .map(|s| s.hwnd())
            .unwrap_or(self.hwnd);
        info.lpVerb = PCWSTR(verb_w.as_ptr());
        info.lpFile = PCWSTR(exe_w.as_ptr());
        info.lpParameters = PCWSTR(params_w.as_ptr());
        info.nShow = SW_SHOWNORMAL.0;
        let result = unsafe { ShellExecuteExW(&mut info) };
        match result {
            Ok(()) => {
                if !info.hProcess.0.is_null() {
                    let integrity = process_integrity_rid(info.hProcess);
                    if integrity.unwrap_or(0) < 0x3000 {
                        unsafe {
                            let _ = TerminateProcess(info.hProcess, 1);
                            let _ = CloseHandle(info.hProcess);
                        }
                        crate::logging::warn(&format!(
                            "提权重启未生效：新进程完整性级别为 {integrity:?}，已终止该进程"
                        ));
                        return Err(
                            "系统没有实际提升新进程权限（可能是工作区 exe 带有低完整性标签）。请改用安装副本 %LOCALAPPDATA%\\Programs\\JustMute\\JustMute.exe，或退出后右键 exe → 以管理员身份运行。"
                                .into(),
                        );
                    }
                    unsafe {
                        let _ = CloseHandle(info.hProcess);
                    }
                }
                crate::logging::info(&format!(
                    "已请求以管理员身份重新启动 JustMute：{exe}（参数：{parameters}）"
                ));
                Ok(())
            }
            Err(e) => {
                let last = unsafe { GetLastError() };
                if last == ERROR_CANCELLED {
                    Err("已取消用户账户控制".into())
                } else {
                    Err(format!("{e}（错误 {}）", last.0))
                }
            }
        }
    }

    // ---- state / presentation ------------------------------------------

    pub(crate) fn visual_state(&self) -> BadgeState {
        if self.active_transient_error().is_some() {
            return BadgeState::Error;
        }
        if self.last_snapshot.error.is_some() || self.last_snapshot.muted.is_none() {
            BadgeState::Error
        } else if self.last_snapshot.muted == Some(true) {
            BadgeState::Muted
        } else {
            BadgeState::Live
        }
    }

    fn active_transient_error(&self) -> Option<&str> {
        self.transient_error
            .as_ref()
            .filter(|t| Instant::now() < t.until)
            .map(|t| t.message.as_str())
    }

    pub(crate) fn current_tray_tooltip(&self) -> String {
        tray::tooltip_for(
            &self.config.hotkey.label(),
            &self.last_snapshot,
            self.active_transient_error(),
        )
    }

    fn sync_ui(&mut self) {
        let state = self.visual_state();
        if state != BadgeState::Live {
            // No live loudness is possible while muted/unavailable. Stop the
            // metering stream immediately so the Windows mic-in-use indicator
            // does not linger.
            self.audio.stop_level_meter();
        }
        self.overlay.set_state(state);
        let visual = match state {
            BadgeState::Muted => TrayVisual::Muted,
            BadgeState::Live => TrayVisual::On,
            BadgeState::Error => TrayVisual::Error,
        };
        let tip = self.current_tray_tooltip();
        self.tray.update(visual, &tip);
    }

    fn set_transient_error(&mut self, message: String) {
        self.transient_error = Some(TransientError {
            message,
            until: Instant::now() + Duration::from_millis(2600),
        });
    }

    // ---- mute actions ---------------------------------------------------

    fn toggle_mute(&mut self, source: &str) {
        if self.shutting_down {
            return;
        }
        match self.audio.toggle() {
            Ok(snapshot) => {
                self.last_snapshot = snapshot.clone();
                self.transient_error = None;
                let cue = match snapshot.muted {
                    Some(true) => Cue::Muted,
                    Some(false) => Cue::Unmuted,
                    None => Cue::Error,
                };
                if self.config.cues_enabled {
                    self.sound.play(cue, self.config.cue_volume);
                }
                crate::logging::info(&format!(
                    "静音已切换（{source}）：muted={:?} 设备={:?}",
                    snapshot.muted, snapshot.device_name
                ));
            }
            Err(error) => {
                // Re-read the real state; the endpoint may have vanished.
                let _ = self.audio.refresh();
                self.last_snapshot = self.audio.snapshot().clone();
                self.set_transient_error(error.clone());
                if self.config.cues_enabled {
                    self.sound.play(Cue::Error, self.config.cue_volume);
                }
                crate::logging::warn(&format!("静音切换失败（{source}）：{error}"));
            }
        }
        self.sync_ui();
    }

    fn on_poll(&mut self) {
        if self.shutting_down {
            return;
        }
        let old = self.last_snapshot.clone();
        if let Some(t) = &self.transient_error {
            if Instant::now() >= t.until {
                self.transient_error = None;
            }
        }
        let transient_active = self.active_transient_error().is_some();
        let new = self.audio.refresh();
        let same_device = old.device_id.is_some() && old.device_id == new.device_id;
        let external_change =
            same_device && old.muted.is_some() && new.muted.is_some() && old.muted != new.muted;
        self.last_snapshot = new.clone();
        if external_change && !transient_active {
            crate::logging::info(&format!(
                "检测到外部静音状态变化：muted={:?} 设备={:?}",
                new.muted, new.device_name
            ));
            if self.config.cues_enabled {
                let cue = if new.muted == Some(true) {
                    Cue::Muted
                } else {
                    Cue::Unmuted
                };
                self.sound.play(cue, self.config.cue_volume);
            }
        }
        self.sync_ui();
        self.poll_count = self.poll_count.wrapping_add(1);
        if self.poll_count % 4 == 0 {
            self.overlay.ensure_topmost();
        }
    }

    /// A 0 % opacity badge is fully transparent and passes mouse input through,
    /// so it is not "on screen" for the purpose of audio metering either.
    fn overlay_visually_shown(&self) -> bool {
        self.config.overlay_enabled && self.config.overlay_opacity > 0
    }

    /// Loudness sampling is only needed while the badge is visible and the
    /// user has not turned the visualisation off. The timer stops completely
    /// otherwise; no audio is sampled (and no CPU is spent) in the background.
    fn level_timer_wanted(&self) -> bool {
        !self.shutting_down
            && self.overlay_visually_shown()
            && self.config.overlay_level_visualization != LevelVisualization::Off
    }

    fn sync_level_timer(&mut self) {
        let wanted = self.level_timer_wanted();
        if wanted && !self.level_timer_on {
            unsafe {
                SetTimer(Some(self.hwnd), LEVEL_TIMER_ID, LEVEL_INTERVAL_MS, None);
            }
            self.level_timer_on = true;
            crate::logging::info("声量采样已启动（共享采集流，仅读取端点峰值）");
        } else if !wanted && self.level_timer_on {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), LEVEL_TIMER_ID);
            }
            self.level_timer_on = false;
            self.audio.stop_level_meter();
            // Drop any residual halo/fill without waiting for decay.
            self.overlay.set_level(0.0);
            crate::logging::info("声量采样已停止，已释放共享采集流");
        }
    }

    /// Sample the capture endpoint's peak meter and feed a perceptual level to
    /// the overlay. Metering is read-only and does not open a capture stream.
    /// Loudness is only displayed while the microphone is actually live: when
    /// muted, unavailable, or during a failed operation the target is silence.
    fn on_level_tick(&mut self) {
        if self.shutting_down || !self.level_timer_on {
            return;
        }
        let live = self.last_snapshot.error.is_none()
            && self.last_snapshot.muted == Some(false)
            && self.active_transient_error().is_none();
        let target = if live && self.overlay_visually_shown() {
            // The endpoint peak meter only ticks while at least one capture
            // stream exists. Keep a shared, sample-ignoring stream alive for as
            // long as (and only as long as) live loudness is actually shown.
            self.audio.ensure_level_meter();
            input_level_from_peak(self.audio.peak_level())
        } else {
            self.audio.stop_level_meter();
            0.0
        };
        self.overlay.set_level(target);
    }

    // ---- tray menu ------------------------------------------------------

    fn execute_command(&mut self, cmd: u32) {
        match cmd {
            CMD_TOGGLE => self.toggle_mute("tray"),
            CMD_TOGGLE_OVERLAY => {
                self.config.overlay_enabled = !self.config.overlay_enabled;
                self.overlay.set_enabled(self.config.overlay_enabled);
                self.sync_level_timer();
                self.save_config_quiet();
            }
            CMD_TOGGLE_CLICKTHROUGH => {
                self.config.overlay_click_through = !self.config.overlay_click_through;
                self.overlay
                    .set_interactive(!self.config.overlay_click_through);
                self.save_config_quiet();
            }
            CMD_TOGGLE_CUES => {
                self.config.cues_enabled = !self.config.cues_enabled;
                self.save_config_quiet();
            }
            CMD_TOGGLE_AUTOSTART => {
                let desired = !self.config.start_on_login;
                match config::apply_autostart(desired) {
                    Ok(()) => {
                        self.config.start_on_login = desired;
                        self.save_config_quiet();
                    }
                    Err(e) => {
                        crate::logging::warn(&e);
                        self.tray.show_error_balloon("开机启动设置失败", &e);
                    }
                }
            }
            CMD_SETTINGS => self.open_settings(),
            CMD_EXIT => self.shutdown(true),
            _ => {}
        }
    }

    fn save_config_quiet(&mut self) {
        if let Err(e) = config::save(&self.config) {
            crate::logging::warn(&e);
            self.tray.show_error_balloon("保存设置失败", &e);
        }
    }

    fn status_menu_line(&self) -> String {
        if let Some(err) = self.active_transient_error() {
            format!("● 操作失败：{}", short_text(err, 28))
        } else if let Some(err) = &self.last_snapshot.error {
            format!("● 麦克风不可用：{}", short_text(err, 28))
        } else {
            let device = short_text(&self.last_snapshot.device_name, 32);
            match self.last_snapshot.muted {
                Some(true) => format!("● 已静音 · {device}"),
                Some(false) => format!("● 麦克风开启 · {device}"),
                None => "● 麦克风不可用".to_string(),
            }
        }
    }

    fn show_tray_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let add = |flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
                       id: u32,
                       text: &str| {
                let w = wide(text);
                let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(w.as_ptr()));
            };
            let add_sep = || {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            };

            let status = self.status_menu_line();
            add(MF_STRING | MF_DISABLED | MF_GRAYED, 0, &status);
            add_sep();

            let hotkey = self.config.hotkey.label();
            let can_toggle = self.last_snapshot.muted.is_some();
            let toggle_label = match self.last_snapshot.muted {
                Some(true) => format!("恢复麦克风\t{hotkey}"),
                _ => format!("静音麦克风\t{hotkey}"),
            };
            if can_toggle {
                add(MF_STRING, CMD_TOGGLE, &toggle_label);
                let _ = SetMenuDefaultItem(menu, CMD_TOGGLE, 0);
            } else {
                add(MF_STRING | MF_GRAYED, CMD_TOGGLE, &toggle_label);
            }
            add_sep();

            let overlay_flag = if self.config.overlay_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            add(overlay_flag, CMD_TOGGLE_OVERLAY, "显示悬浮状态窗");
            let mut click_flags = if self.config.overlay_click_through {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            if !self.config.overlay_enabled {
                click_flags |= MF_GRAYED;
            }
            add(click_flags, CMD_TOGGLE_CLICKTHROUGH, "悬浮窗点击穿透");
            let cue_flag = if self.config.cues_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            add(cue_flag, CMD_TOGGLE_CUES, "提示音");
            let auto_flag = if self.config.start_on_login {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            add(auto_flag, CMD_TOGGLE_AUTOSTART, "开机自启动");
            add_sep();
            add(MF_STRING, CMD_SETTINGS, "设置…");
            add(MF_STRING, CMD_EXIT, "退出 JustMute");

            let mut pt = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let selected = TrackPopupMenuEx(
                menu,
                TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0,
                pt.x,
                pt.y,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let cmd = selected.0 as u32;
            if cmd != 0 {
                self.execute_command(cmd);
            }
        }
    }

    fn on_tray_event(&mut self, lparam: LPARAM) {
        let event = lparam.0 as u32;
        match event {
            WM_LBUTTONUP => self.toggle_mute("tray icon"),
            WM_RBUTTONUP | WM_CONTEXTMENU => self.show_tray_menu(),
            _ => {}
        }
    }

    fn on_overlay_moved(&mut self) {
        let (x, y) = self.overlay.position();
        self.config.overlay_x = Some(x);
        self.config.overlay_y = Some(y);
        self.save_config_quiet();
        crate::logging::info(&format!("悬浮窗位置已保存：({x}, {y})"));
    }

    // ---- settings integration ------------------------------------------

    pub(crate) fn open_settings(&mut self) {
        if let Some(settings) = &self.settings {
            settings.bring_to_front();
            return;
        }
        let devices: Vec<CaptureDeviceInfo> =
            self.audio.list_capture_devices().unwrap_or_else(|e| {
                crate::logging::warn(&e);
                Vec::new()
            });
        let app_ptr = self as *mut App;
        match Settings::open(app_ptr, &self.config, &self.last_snapshot, &devices) {
            Ok(mut settings) => {
                if let Some(warning) = self.tray_warning() {
                    settings.show_warning(&warning);
                }
                self.settings = Some(settings);
            }
            Err(e) => {
                crate::logging::warn(&format!("打开设置窗口失败：{e}"));
                self.tray.show_error_balloon("无法打开设置", &e);
            }
        }
    }

    pub(crate) fn preview_cue(&mut self, cue: Cue, volume: u8) {
        self.sound.play(cue, volume);
    }

    /// Called by the settings window when its hotkey button enters capture
    /// mode. Temporarily releases the global hotkey so the new chord can be
    /// pressed without triggering the old one.
    pub(crate) fn begin_hotkey_capture(&mut self) {
        if self.hotkey_registered {
            self.config.hotkey.unregister(self.hwnd);
            self.hotkey_registered = false;
        }
        self.hotkey_capture_active = true;
        crate::logging::info("进入快捷键录制模式");
    }

    /// Called when capture finishes (valid key or cancelled).
    pub(crate) fn end_hotkey_capture(&mut self) {
        self.hotkey_capture_active = false;
        if !self.hotkey_registered {
            match self.config.hotkey.register(self.hwnd) {
                Ok(()) => {
                    self.hotkey_registered = true;
                    crate::logging::info(&format!("快捷键已恢复：{}", self.config.hotkey.label()));
                }
                Err(e) => {
                    self.hotkey_registered = false;
                    self.startup_hotkey_error = Some(e.clone());
                    crate::logging::warn(&format!("快捷键恢复失败：{e}"));
                }
            }
        }
    }

    pub(crate) fn apply_settings(&mut self, draft: SettingsDraft) -> Result<(), String> {
        // A save click normally ends capture first via focus loss, but make
        // sure no stale capture flag or missing registration survives.
        self.hotkey_capture_active = false;
        let old_hotkey: Hotkey = self.config.hotkey;
        let old_registered = self.hotkey_registered;

        let hotkey_changed = draft.hotkey != old_hotkey;
        if hotkey_changed {
            if old_registered {
                old_hotkey.unregister(self.hwnd);
                self.hotkey_registered = false;
            }
            match draft.hotkey.register(self.hwnd) {
                Ok(()) => self.hotkey_registered = true,
                Err(e) => {
                    if old_registered {
                        let _ = old_hotkey.register(self.hwnd);
                        self.hotkey_registered = true;
                    }
                    return Err(e);
                }
            }
        }

        let rollback_hotkey = |app: &mut App, old_registered: bool| {
            if hotkey_changed {
                draft.hotkey.unregister(app.hwnd);
                app.hotkey_registered = false;
                if old_registered {
                    let _ = old_hotkey.register(app.hwnd);
                    app.hotkey_registered = true;
                }
            }
        };

        if draft.start_on_login != self.config.start_on_login {
            if let Err(e) = config::apply_autostart(draft.start_on_login) {
                rollback_hotkey(self, old_registered);
                return Err(format!("设置开机启动失败：{e}"));
            }
        }

        let old_device = self.config.mute_device.clone();
        let mut new_cfg = self.config.clone();
        new_cfg.hotkey = draft.hotkey;
        new_cfg.mute_device = draft.mute_device.clone();
        new_cfg.overlay_enabled = draft.overlay_enabled;
        new_cfg.overlay_click_through = draft.overlay_click_through;
        new_cfg.overlay_opacity = draft.overlay_opacity.min(100);
        new_cfg.overlay_theme = draft.overlay_theme;
        let requested_radius = draft
            .overlay_corner_radius
            .min(crate::render::MAX_CORNER_RADIUS as u8);
        // Store `None` (follow theme) whenever the chosen radius is the
        // selected theme's default; only a genuine custom value becomes an
        // explicit override in config.json.
        new_cfg.overlay_corner_radius =
            if requested_radius == draft.overlay_theme.default_corner_radius() {
                None
            } else {
                Some(requested_radius)
            };
        new_cfg.overlay_level_visualization = draft.overlay_level_visualization;
        new_cfg.cues_enabled = draft.cues_enabled;
        new_cfg.cue_volume = draft.cue_volume.min(100);
        new_cfg.start_on_login = draft.start_on_login;
        new_cfg.restore_on_exit = draft.restore_on_exit;
        if draft.reset_position {
            new_cfg.overlay_x = None;
            new_cfg.overlay_y = None;
        }
        self.config = new_cfg;

        if old_device != self.config.mute_device {
            self.audio.set_preferred(self.config.mute_device.clone());
            self.last_snapshot = self.audio.snapshot().clone();
        } else {
            let _ = self.audio.refresh();
            self.last_snapshot = self.audio.snapshot().clone();
        }
        self.transient_error = None;

        self.overlay.set_opacity(self.config.overlay_opacity);
        self.overlay
            .set_interactive(!self.config.overlay_click_through);
        self.overlay.set_theme(self.config.overlay_theme);
        self.overlay
            .set_corner_radius(self.config.effective_overlay_corner_radius() as f32);
        self.overlay
            .set_level_style(self.config.overlay_level_visualization);
        self.overlay.set_enabled(self.config.overlay_enabled);
        self.sync_level_timer();
        if draft.reset_position {
            self.overlay.reset_position();
        }
        self.sync_ui();

        if let Err(e) = config::save(&self.config) {
            crate::logging::warn(&e);
            return Err(format!("设置已应用，但写入配置文件失败：{e}"));
        }
        crate::logging::info(&format!(
            "设置已保存：hotkey={} device={:?} cues={} overlay={} clickthrough={} opacity={} theme={} corner_radius={} level_visualization={}",
            self.config.hotkey.label(),
            self.config.mute_device,
            self.config.cues_enabled,
            self.config.overlay_enabled,
            self.config.overlay_click_through,
            self.config.overlay_opacity,
            self.config.overlay_theme.key(),
            self.config.effective_overlay_corner_radius(),
            self.config.overlay_level_visualization.key()
        ));
        Ok(())
    }

    // ---- shutdown -------------------------------------------------------

    pub(crate) fn shutdown(&mut self, restore_mic: bool) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), POLL_TIMER_ID);
            let _ = KillTimer(Some(self.hwnd), LEVEL_TIMER_ID);
        }
        self.level_timer_on = false;
        self.audio.stop_level_meter();
        self.hotkey_capture_active = false;
        if self.hotkey_registered {
            self.config.hotkey.unregister(self.hwnd);
            self.hotkey_registered = false;
        }
        if restore_mic && self.config.restore_on_exit {
            self.audio.restore_owned();
        }
        self.sound.stop();
        if let Some(settings) = self.settings.take() {
            unsafe {
                let _ = DestroyWindow(settings.hwnd());
            }
            drop(settings);
        }
        self.overlay.destroy();
        self.tray.remove();
        crate::logging::info("JustMute 退出");
        unsafe {
            PostQuitMessage(0);
        }
    }

    fn handle_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_HOTKEY if wparam.0 == HOTKEY_ID as usize => {
                if !self.hotkey_capture_active {
                    self.toggle_mute("hotkey");
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == POLL_TIMER_ID => {
                self.on_poll();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == LEVEL_TIMER_ID => {
                self.on_level_tick();
                LRESULT(0)
            }
            tray::WM_TRAY => {
                self.on_tray_event(lparam);
                LRESULT(0)
            }
            WM_APP_OVERLAY_TOGGLE => {
                if !self.hotkey_capture_active {
                    self.toggle_mute("overlay");
                }
                LRESULT(0)
            }
            WM_APP_OVERLAY_MENU => {
                self.show_tray_menu();
                LRESULT(0)
            }
            WM_APP_OVERLAY_MOVED => {
                self.on_overlay_moved();
                LRESULT(0)
            }
            WM_APP_SETTINGS_CLOSED => {
                if self.hotkey_capture_active {
                    self.end_hotkey_capture();
                }
                self.settings = None;
                self.sync_ui();
                LRESULT(0)
            }
            m if m != 0 && m == self.show_settings_msg => {
                if wparam.0 == 1 {
                    // Second-instance CLI helper: `justmute.exe --toggle`.
                    if !self.hotkey_capture_active {
                        self.toggle_mute("cli");
                    }
                } else if wparam.0 == 2 {
                    self.shutdown(true);
                } else {
                    self.open_settings();
                }
                LRESULT(0)
            }
            m if m != 0 && m == self.taskbar_created_msg => {
                let previous = self.tray_error;
                let ok = self.tray.re_add();
                self.apply_tray_result(ok, previous);
                self.sync_ui();
                LRESULT(0)
            }
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    self.shutdown(true);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                self.shutdown(true);
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            WM_NCDESTROY => {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

fn short_text(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn process_integrity_rid(process: HANDLE) -> Option<u32> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut buffer = [0u64; 32];
        let mut returned = 0u32;
        let result = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
            std::mem::size_of_val(&buffer) as u32,
            &mut returned,
        );
        let _ = CloseHandle(token);
        result.ok()?;
        let sid = *(buffer.as_ptr() as *const *mut u8);
        if sid.is_null() {
            return None;
        }
        let count = *sid.add(1) as usize;
        if count == 0 {
            return None;
        }
        Some(*(sid.add(8 + (count - 1) * 4) as *const u32))
    }
}

fn current_integrity_rid() -> Option<u32> {
    unsafe { process_integrity_rid(GetCurrentProcess()) }
}

fn ensure_controller_class(hinstance: HINSTANCE) -> Result<(), String> {
    unsafe {
        let class = wide(CONTROLLER_CLASS);
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(controller_wndproc),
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
                return Err(format!("注册主窗口类失败：{}", err.0));
            }
        }
    }
    Ok(())
}

unsafe extern "system" fn controller_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = &mut *ptr;
    app.handle_message(hwnd, msg, wparam, lparam)
}

/// Start the UI. COM must already be initialised on this thread.
pub fn run(autostart: bool, elevated_restart: bool, adopt_mute: bool) -> Result<(), String> {
    let (config, existed) = config::load();
    let hinstance = unsafe {
        let module = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        HINSTANCE(module.0)
    };
    ensure_controller_class(hinstance)?;
    let class = wide(CONTROLLER_CLASS);
    let title = wide("JustMute Controller");
    let hwnd = unsafe {
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .map_err(|e| format!("创建主窗口失败：{e}"))?;

    let mut app = App::new(hwnd, config)?;
    if adopt_mute && app.audio.adopt_current_mute() {
        crate::logging::info("已接管重启前的静音状态");
    }
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *app as *mut App as isize);
    }
    if existed {
        crate::logging::info("已加载现有配置");
    }
    app.initialize(!autostart, !autostart && !elevated_restart);

    let mut msg = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if result.0 == 0 || result.0 == -1 {
            break;
        }
        if let Some(settings) = &app.settings {
            if !app.hotkey_capture_active
                && crate::settings::dialog_message(settings.hwnd(), &mut msg)
            {
                continue;
            }
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if !app.shutting_down {
        app.shutdown(true);
    }
    drop(app);
    Ok(())
}
