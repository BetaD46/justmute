//! Windows Core Audio capture-endpoint control.
//!
//! The microphone is muted at the capture endpoint itself (via
//! `IAudioEndpointVolume`), so every application capturing from the same
//! endpoint gets silence without relying on per-application mute buttons.
//!
//! State is read back from Windows after every change and synchronized on a
//! low-frequency timer. That makes headset mute buttons, the Windows sound
//! settings and device hot-plugging visible to the UI and avoids the classic
//! "the badge says muted but the mic is live" failure mode.

use std::ptr;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToString, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

use crate::winutil::{pwstr_to_string, wide};

const NAME_BUF_LEN: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioSnapshot {
    /// Endpoint currently being controlled. `None` when no device is available.
    pub device_id: Option<String>,
    pub device_name: String,
    /// Actual mute state read back from the endpoint. `None` means unknown /
    /// unavailable.
    pub muted: Option<bool>,
    /// True when following the default communications capture endpoint.
    pub follow_default: bool,
    /// Persistent error such as "no microphone" or "pinned device missing".
    pub error: Option<String>,
}

impl AudioSnapshot {
    pub fn unavailable(reason: impl Into<String>, follow_default: bool) -> Self {
        Self {
            device_id: None,
            device_name: String::new(),
            muted: None,
            follow_default,
            error: Some(reason.into()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CaptureDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default_communications: bool,
    pub muted: Option<bool>,
}

struct OpenEndpoint {
    id: String,
    name: String,
    volume: IAudioEndpointVolume,
    /// Endpoint-level peak meter. Optional because a few drivers expose no
    /// metering interface; mute control must keep working without it.
    meter: Option<IAudioMeterInformation>,
    muted: bool,
    #[allow(dead_code)]
    device: IMMDevice,
}

/// A shared-mode capture stream kept alive solely to make Windows' endpoint
/// peak meter report live loudness. No samples are read, stored, or sent
/// anywhere. Shared mode lets meetings keep capturing the same microphone.
struct LevelCapture {
    client: IAudioClient,
}

impl Drop for LevelCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

pub struct AudioController {
    enumerator: IMMDeviceEnumerator,
    preferred: Option<String>,
    open: Option<OpenEndpoint>,
    /// Present only while the live-level display is visible and the mic is
    /// unmuted. Stopping the capture stream removes the Windows mic-in-use
    /// indicator and makes metering cost nothing while hidden.
    level_capture: Option<LevelCapture>,
    /// Set after a stream-start failure so the 30 Hz sampler does not retry in
    /// a loop. Cleared when the stream is stopped or the target device changes.
    level_meter_failed: bool,
    /// Endpoint this tool muted and is responsible for restoring.
    owned_mute: Option<String>,
    snapshot: AudioSnapshot,
}

impl AudioController {
    pub fn new(preferred: Option<String>) -> Result<Self, String> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| format!("无法初始化 Windows 音频系统：{e}"))?;
        let snapshot = AudioSnapshot::unavailable("尚未读取麦克风状态", preferred.is_none());
        Ok(Self {
            enumerator,
            preferred,
            open: None,
            level_capture: None,
            level_meter_failed: false,
            owned_mute: None,
            snapshot,
        })
    }

    pub fn snapshot(&self) -> &AudioSnapshot {
        &self.snapshot
    }

    /// Raw capture-endpoint peak in `0.0..=1.0`, straight from Windows'
    /// `IAudioMeterInformation`. This is the peak of the signal arriving at the
    /// endpoint, before the endpoint mute is applied, so callers must gate it
    /// on the live (unmuted) state before showing it.
    ///
    /// Metering is read-only and does not open a recording stream: it never
    /// causes the Windows microphone-in-use indicator and never consumes audio
    /// that meeting applications need. A missing or broken meter is treated as
    /// silence; mute control is unaffected.
    pub fn peak_level(&self) -> f32 {
        self.open
            .as_ref()
            .and_then(|ep| ep.meter.as_ref())
            .and_then(|meter| unsafe { meter.GetPeakValue().ok() })
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0))
            .unwrap_or(0.0)
    }

    /// Start the shared-mode capture stream that feeds Windows' endpoint peak
    /// meter. Idempotent. A failure is logged once and leaves mute control and
    /// the rest of the app fully functional (the badge simply shows no level).
    pub fn ensure_level_meter(&mut self) -> bool {
        if self.level_capture.is_some() {
            return true;
        }
        if self.level_meter_failed {
            return false;
        }
        let Some(ep) = self.open.as_ref() else {
            return false;
        };
        match open_level_capture(&ep.device) {
            Ok(capture) => {
                self.level_capture = Some(capture);
                true
            }
            Err(e) => {
                self.level_meter_failed = true;
                crate::logging::warn(&format!("无法开始声量监测（静音与悬浮窗不受影响）：{e}"));
                false
            }
        }
    }

    /// Stop and release the loudness capture stream. Safe to call repeatedly.
    pub fn stop_level_meter(&mut self) {
        self.level_capture = None;
        self.level_meter_failed = false;
    }

    /// True when this process is responsible for restoring a mute it applied.
    pub fn owns_mute(&self) -> bool {
        self.owned_mute.is_some()
    }

    /// Take ownership of a mute that is already active on the current endpoint.
    /// Used when handing state to an elevated replacement process, so a mute
    /// that was active before the restart is not silently left behind later.
    pub fn adopt_current_mute(&mut self) -> bool {
        if let Some(endpoint) = &self.open {
            if endpoint.muted {
                self.owned_mute = Some(endpoint.id.clone());
                return true;
            }
        }
        false
    }

    pub fn set_preferred(&mut self, preferred: Option<String>) {
        if self.preferred == preferred {
            return;
        }
        self.preferred = preferred;
        self.refresh();
    }

    /// Read the actual endpoint state and follow device changes. Never panics;
    /// failures become an unavailable/error snapshot for the UI.
    pub fn refresh(&mut self) -> AudioSnapshot {
        let follow_default = self.preferred.is_none();
        let resolved = self.resolve_target();
        let (target_id, device) = match resolved {
            Ok(v) => v,
            Err(reason) => {
                self.open = None;
                self.level_capture = None;
                self.level_meter_failed = false;
                self.snapshot = AudioSnapshot::unavailable(reason, follow_default);
                return self.snapshot.clone();
            }
        };

        let target_changed = self
            .open
            .as_ref()
            .map(|ep| ep.id != target_id)
            .unwrap_or(true);
        if target_changed {
            // The old capture stream belongs to the previous endpoint. Drop it
            // before replacing the endpoint; the next 30 Hz tick reacquires one
            // for the new device when the visualisation still needs it.
            self.level_capture = None;
            self.level_meter_failed = false;
            let carry_mute = self.owned_mute.is_some();
            // If we muted the previous device and the target changes (e.g. the
            // user switches headset, or the old headset is unplugged), release
            // the old endpoint if it is still around and keep the new one muted
            // so a live microphone doesn't silently appear.
            if let Some(old_id) = self.owned_mute.clone() {
                if old_id != target_id {
                    let _ = self.set_device_mute_by_id(&old_id, false);
                }
            }
            match self.open_endpoint(&target_id, &device) {
                Ok(mut ep) => {
                    if carry_mute {
                        match set_and_verify_mute(&ep.volume) {
                            Ok(actual) => {
                                ep.muted = actual;
                                if actual {
                                    self.owned_mute = Some(target_id.clone());
                                } else {
                                    self.owned_mute = None;
                                }
                            }
                            Err(e) => {
                                crate::logging::warn(&format!("切换设备后继承静音失败：{e}"));
                                self.owned_mute = None;
                                ep.muted = unsafe {
                                    ep.volume.GetMute().map(|m| m.as_bool()).unwrap_or(false)
                                };
                            }
                        }
                    }
                    self.open = Some(ep);
                }
                Err(reason) => {
                    self.open = None;
                    self.level_capture = None;
                    self.level_meter_failed = false;
                    self.snapshot = AudioSnapshot::unavailable(reason, follow_default);
                    return self.snapshot.clone();
                }
            }
        }

        // Read the state back from Windows. This also catches external changes
        // (headset mute button, Windows Settings, another utility).
        let mut read_failed: Option<String> = None;
        if let Some(ep) = self.open.as_mut() {
            match unsafe { ep.volume.GetMute() } {
                Ok(value) => {
                    let actual = value.as_bool();
                    ep.muted = actual;
                    if !actual && self.owned_mute.as_deref() == Some(ep.id.as_str()) {
                        // Something else unmuted it: it is no longer our mute.
                        self.owned_mute = None;
                    }
                }
                Err(e) => {
                    read_failed = Some(format!("读取麦克风静音状态失败：{e}"));
                }
            }
        }

        match (read_failed, self.open.as_ref()) {
            (Some(err), _) => {
                self.open = None;
                self.level_capture = None;
                self.level_meter_failed = false;
                self.snapshot = AudioSnapshot::unavailable(err, follow_default);
            }
            (None, Some(ep)) => {
                self.snapshot = AudioSnapshot {
                    device_id: Some(ep.id.clone()),
                    device_name: ep.name.clone(),
                    muted: Some(ep.muted),
                    follow_default,
                    error: None,
                };
            }
            (None, None) => {
                self.snapshot = AudioSnapshot::unavailable("未检测到可用的麦克风", follow_default);
            }
        }
        self.snapshot.clone()
    }

    /// Toggle the active endpoint's mute state. Returns the fresh snapshot on
    /// success. The result is verified by reading the endpoint back.
    pub fn toggle(&mut self) -> Result<AudioSnapshot, String> {
        let ep = self
            .open
            .as_mut()
            .ok_or_else(|| "当前没有可用的麦克风".to_string())?;
        let target = !ep.muted;
        let outcome = set_mute_verified(&ep.volume, target);
        match outcome {
            Ok(actual) => {
                ep.muted = actual;
                if actual {
                    self.owned_mute = Some(ep.id.clone());
                } else if self.owned_mute.as_deref() == Some(ep.id.as_str()) {
                    self.owned_mute = None;
                }
                self.snapshot = AudioSnapshot {
                    device_id: Some(ep.id.clone()),
                    device_name: ep.name.clone(),
                    muted: Some(actual),
                    follow_default: self.preferred.is_none(),
                    error: None,
                };
                Ok(self.snapshot.clone())
            }
            Err(e) => {
                // Re-read whatever state Windows actually has. If the endpoint
                // vanished, the next refresh will reacquire it.
                if let Ok(current) = unsafe { ep.volume.GetMute() } {
                    ep.muted = current.as_bool();
                }
                let friendly = format!("切换麦克风失败：{e}");
                self.snapshot.error = Some(friendly.clone());
                Err(friendly)
            }
        }
    }

    /// Restore an endpoint muted by this tool. Called on graceful exit and
    /// before changing target if necessary. Uses a direct endpoint open so it
    /// still works when the device is no longer the current default.
    pub fn restore_owned(&mut self) {
        if let Some(id) = self.owned_mute.take() {
            let result = self.set_device_mute_by_id(&id, false);
            if let Err(e) = &result {
                crate::logging::warn(&format!("退出恢复麦克风失败（{id}）：{e}"));
            }
            if let Some(ep) = self.open.as_mut() {
                if ep.id == id {
                    if let Ok(m) = unsafe { ep.volume.GetMute() } {
                        ep.muted = m.as_bool();
                        if let Some(snap) = self.snapshot.muted.as_mut() {
                            *snap = ep.muted;
                        }
                    }
                }
            }
        }
    }

    /// Enumerate active capture endpoints for the settings window.
    pub fn list_capture_devices(&self) -> Result<Vec<CaptureDeviceInfo>, String> {
        unsafe {
            let default_comms = self
                .enumerator
                .GetDefaultAudioEndpoint(eCapture, eCommunications)
                .ok()
                .and_then(|d| self.endpoint_id(&d).ok());
            let collection = self
                .enumerator
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
                .map_err(|e| format!("枚举输入设备失败：{e}"))?;
            let count = collection
                .GetCount()
                .map_err(|e| format!("枚举输入设备失败：{e}"))?;
            let mut list = Vec::with_capacity(count as usize);
            for index in 0..count {
                let Ok(device) = collection.Item(index) else {
                    continue;
                };
                let id = match self.endpoint_id(&device) {
                    Ok(id) => id,
                    Err(_) => continue,
                };
                let name = device_friendly_name(&device).unwrap_or_else(|| "未知麦克风".into());
                let muted = device
                    .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                    .ok()
                    .and_then(|v| v.GetMute().ok())
                    .map(|m| m.as_bool());
                list.push(CaptureDeviceInfo {
                    is_default_communications: default_comms.as_deref() == Some(id.as_str()),
                    id,
                    name,
                    muted,
                });
            }
            list.sort_by(|a, b| {
                b.is_default_communications
                    .cmp(&a.is_default_communications)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            Ok(list)
        }
    }

    // ---- internals -----------------------------------------------------

    fn resolve_target(&self) -> Result<(String, IMMDevice), String> {
        unsafe {
            if let Some(id) = &self.preferred {
                let wide_id = wide(id);
                let device = self
                    .enumerator
                    .GetDevice(PCWSTR(wide_id.as_ptr()))
                    .map_err(|_| "找不到已固定的麦克风（可能已断开或被禁用）".to_string())?;
                let state = device
                    .GetState()
                    .map_err(|e| format!("无法读取麦克风状态：{e}"))?;
                if state != DEVICE_STATE_ACTIVE {
                    return Err("已固定的麦克风当前不可用（可能已断开或被禁用）".into());
                }
                return Ok((id.clone(), device));
            }

            let device = self
                .enumerator
                .GetDefaultAudioEndpoint(eCapture, eCommunications)
                .or_else(|_| self.enumerator.GetDefaultAudioEndpoint(eCapture, eConsole))
                .map_err(|_| "未检测到可用的麦克风".to_string())?;
            // A default endpoint whose state is not active is unusable.
            if let Ok(state) = device.GetState() {
                if state != DEVICE_STATE_ACTIVE {
                    return Err("默认麦克风当前不可用".into());
                }
            }
            let id = self.endpoint_id(&device)?;
            Ok((id, device))
        }
    }

    fn endpoint_id(&self, device: &IMMDevice) -> Result<String, String> {
        unsafe {
            let ptr: PWSTR = device
                .GetId()
                .map_err(|e| format!("无法读取设备 ID：{e}"))?;
            let id = pwstr_to_string(ptr);
            CoTaskMemFree(Some(ptr.0 as *const core::ffi::c_void));
            if id.is_empty() {
                Err("设备 ID 为空".into())
            } else {
                Ok(id)
            }
        }
    }

    fn open_endpoint(&self, id: &str, device: &IMMDevice) -> Result<OpenEndpoint, String> {
        unsafe {
            let volume: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("无法打开麦克风控制接口：{e}"))?;
            let meter: Option<IAudioMeterInformation> = device
                .Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                .ok();
            let muted = volume
                .GetMute()
                .map_err(|e| format!("无法读取麦克风静音状态：{e}"))?
                .as_bool();
            let name = device_friendly_name(device).unwrap_or_else(|| "麦克风".into());
            Ok(OpenEndpoint {
                id: id.to_string(),
                name,
                volume,
                meter,
                muted,
                device: device.clone(),
            })
        }
    }

    fn set_device_mute_by_id(&self, id: &str, muted: bool) -> Result<(), String> {
        unsafe {
            let wide_id = wide(id);
            let device = self
                .enumerator
                .GetDevice(PCWSTR(wide_id.as_ptr()))
                .map_err(|e| format!("找不到设备：{e}"))?;
            let state = device.GetState().map_err(|e| e.to_string())?;
            if state != DEVICE_STATE_ACTIVE {
                return Err("设备当前不可用".into());
            }
            let volume: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| e.to_string())?;
            volume
                .SetMute(muted, ptr::null())
                .map_err(|e| e.to_string())?;
            let actual = volume.GetMute().map_err(|e| e.to_string())?.as_bool();
            if actual != muted {
                return Err("系统未接受静音状态修改".into());
            }
            Ok(())
        }
    }
}

/// Convert a raw peak amplitude into a perceptual 0..=1 display level.
///
/// Microphone peaks span a huge range: headset noise sits around -60 dBFS while
/// normal speech peaks around -20..-5 dBFS. A linear bar would barely move for
/// speech, so map decibels over a -42..-5 dBFS window and apply a gentle power
/// curve. Values below the window show as silence, which keeps room noise from
/// lighting the halo; values at or above -5 dBFS show as full strength.
pub fn input_level_from_peak(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return 0.0;
    }
    const FLOOR_DB: f32 = -42.0;
    const CEILING_DB: f32 = -5.0;
    let db = 20.0 * peak.min(1.0).log10();
    let normalised = ((db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).clamp(0.0, 1.0);
    normalised.powf(0.85)
}

fn set_mute_verified(volume: &IAudioEndpointVolume, muted: bool) -> Result<bool, String> {
    unsafe {
        volume
            .SetMute(muted, ptr::null())
            .map_err(|e| format!("{e}"))?;
        let actual = volume
            .GetMute()
            .map_err(|e| format!("回读静音状态失败：{e}"))?
            .as_bool();
        if actual != muted {
            return Err("系统没有接受静音状态（回读不一致）".into());
        }
        Ok(actual)
    }
}

/// Used when carrying a mute across a device switch. Tries to mute the new
/// endpoint and returns its actual state.
fn set_and_verify_mute(volume: &IAudioEndpointVolume) -> Result<bool, String> {
    set_mute_verified(volume, true)
}

/// Open a shared-mode capture stream without consuming its samples. Windows'
/// capture endpoint only reports a live peak while at least one stream is
/// active, so this is what makes the loudness visualisation react even when no
/// meeting/recording application is currently capturing. Shared mode is
/// deliberate: it coexists with meeting software and never takes exclusive
/// control of the microphone. The stream is stopped as soon as the badge is
/// hidden/muted or level visualisation is disabled.
fn open_level_capture(device: &IMMDevice) -> Result<LevelCapture, String> {
    unsafe {
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("打开采集客户端失败：{e}"))?;
        let format = client
            .GetMixFormat()
            .map_err(|e| format!("读取混音格式失败：{e}"))?;
        // Shared mode requires a 0 periodicity (the engine chooses the period).
        // A 200 ms buffer is plenty; we only need the stream to be alive.
        let initialised =
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 2_000_000, 0, format, None);
        // GetMixFormat allocates with CoTaskMemAlloc; always release it after
        // Initialize, even when initialization failed.
        CoTaskMemFree(Some(format as *const core::ffi::c_void));
        initialised.map_err(|e| format!("初始化采集流失败：{e}"))?;
        client.Start().map_err(|e| format!("启动采集流失败：{e}"))?;
        Ok(LevelCapture { client })
    }
}

fn device_friendly_name(device: &IMMDevice) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let key: PROPERTYKEY = PKEY_Device_FriendlyName;
        let prop: PROPVARIANT = store.GetValue(&key).ok()?;
        let mut buf = [0u16; NAME_BUF_LEN];
        let converted = PropVariantToString(&prop, &mut buf);
        converted.ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let name = String::from_utf16_lossy(&buf[..len]);
        let name = name.trim().to_string();
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

/// Returns true when a mic endpoint is active, for quick diagnostics.
#[allow(dead_code)]
pub fn any_capture_endpoint_active() -> bool {
    let Ok(controller) = AudioController::new(None) else {
        return false;
    };
    controller
        .list_capture_devices()
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_level_is_bounded_and_monotonic() {
        assert_eq!(input_level_from_peak(-1.0), 0.0);
        assert_eq!(input_level_from_peak(f32::NAN), 0.0);
        assert_eq!(input_level_from_peak(0.0), 0.0);
        assert_eq!(input_level_from_peak(0.001), 0.0);
        assert_eq!(input_level_from_peak(1.0), 1.0);
        assert_eq!(input_level_from_peak(4.0), 1.0);

        let mut previous = 0.0;
        for peak in [0.01, 0.02, 0.04, 0.08, 0.16, 0.32, 0.5] {
            let current = input_level_from_peak(peak);
            assert!(
                current > previous,
                "level for {peak} should exceed previous {previous}"
            );
            assert!((0.0..=1.0).contains(&current));
            previous = current;
        }
        assert!(previous < 1.0);
        assert_eq!(input_level_from_peak(0.7), 1.0);
    }

    #[test]
    fn normal_speech_is_visibly_above_noise() {
        let noise = input_level_from_peak(0.004);
        let quiet_speech = input_level_from_peak(0.04);
        let loud_speech = input_level_from_peak(0.4);
        assert!(noise < 0.05, "noise should be invisible, got {noise}");
        assert!(
            quiet_speech > 0.25,
            "speech should move the meter, got {quiet_speech}"
        );
        assert!(
            loud_speech > 0.85,
            "loud speech should nearly fill, got {loud_speech}"
        );
    }
}
