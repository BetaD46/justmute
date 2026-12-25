//! Read-only Core Audio helpers for JustMute (active capture endpoints, friendly
//! names, default capture endpoints, endpoint mute state).
//!
//! # Safety / side effects
//!
//! Everything here is observation-only **except** [`set_mute`] /
//! [`set_endpoint_mute`]. Those two functions exist solely so that the `SetMute`
//! call signature is compile-checked; neither the `audio-probe` binary nor the unit
//! tests call them. Never call them from the probe.
//!
//! # COM lifetime
//!
//! Create a [`ComGuard`] first, then an [`AudioProbe`]. Declare the guard *before*
//! the probe so COM interfaces are released before `CoUninitialize` runs.

use std::ffi::c_void;
use std::ptr;

use windows::core::{Error, Result, BOOL, BSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{E_FAIL, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, ERole, IMMDevice, IMMDeviceCollection,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

/// RAII COM apartment guard for the probe.
///
/// Calls `CoInitializeEx(None, COINIT_MULTITHREADED)` and `CoUninitialize` on drop.
/// If COM was already initialized on this thread with a different apartment model
/// (`RPC_E_CHANGED_MODE`), it leaves the existing apartment alone and skips
/// `CoUninitialize`, because this guard did not add a reference count.
pub struct ComGuard {
    should_uninitialize: bool,
}

impl ComGuard {
    /// Enters a multithreaded COM apartment.
    pub fn init_mta() -> Result<Self> {
        // SAFETY: null reserved pointer is the documented way to initialize COM.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninitialize: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninitialize: false,
            })
        } else {
            Err(Error::from_hresult(hr))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            // SAFETY: paired with the successful CoInitializeEx in init_mta().
            unsafe { CoUninitialize() };
        }
    }
}

/// Snapshot of one capture endpoint. Plain data: no COM pointers are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointInfo {
    /// `IMMDevice::GetId()` endpoint ID, e.g. `{0.0.1.00000000}.{guid}`.
    pub id: String,
    /// `PKEY_Device_FriendlyName` from the device property store.
    pub friendly_name: String,
    /// Logical mute state from `IAudioEndpointVolume::GetMute`.
    /// `None` means `GetMute` could not be read; see [`EndpointInfo::mute_error`].
    pub muted: Option<bool>,
    /// Raw `windows::core::BOOL` value returned in the `GetMute` out-parameter.
    /// `BOOL(0)` = unmuted; non-zero (typically `-1` / `0xFFFF_FFFF`) = muted.
    pub mute_raw: Option<i32>,
    /// Human-readable error when activating the endpoint volume or calling
    /// `GetMute` failed.
    pub mute_error: Option<String>,
}

/// Thin wrapper around the Core Audio device enumerator.
pub struct AudioProbe {
    enumerator: IMMDeviceEnumerator,
}

impl AudioProbe {
    /// Creates the `MMDeviceEnumerator` COM object.
    ///
    /// `MMDeviceEnumerator` is the CLSID constant; in `windows` 0.62 it is named
    /// without the `CLSID_` prefix. COM must already be initialized (see [`ComGuard`]).
    pub fn new() -> Result<Self> {
        // SAFETY: COM is initialized by the caller; MMDeviceEnumerator is an in-proc
        // COM class implementing IMMDeviceEnumerator.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok(Self { enumerator })
    }

    /// Borrows the underlying enumerator (e.g. for `GetDevice` or endpoint
    /// notification callbacks).
    pub fn enumerator(&self) -> &IMMDeviceEnumerator {
        &self.enumerator
    }

    /// Enumerates active capture endpoints:
    /// `EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)`.
    pub fn active_capture_devices(&self) -> Result<Vec<IMMDevice>> {
        // SAFETY: eCapture = capture (microphone) endpoints, DEVICE_STATE_ACTIVE = 0x1.
        let collection: IMMDeviceCollection = unsafe {
            self.enumerator
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?
        };
        let count = unsafe { collection.GetCount()? };
        let mut devices = Vec::with_capacity(count as usize);
        for index in 0..count {
            devices.push(unsafe { collection.Item(index)? });
        }
        Ok(devices)
    }

    /// Enumerates active capture endpoints and reads id / friendly name / mute state.
    pub fn active_capture_endpoints(&self) -> Result<Vec<EndpointInfo>> {
        Ok(self
            .active_capture_devices()?
            .iter()
            .map(probe_endpoint)
            .collect())
    }

    /// Resolves the default capture endpoint for a role via
    /// `GetDefaultAudioEndpoint(eCapture, role)`.
    ///
    /// * `eCommunications` — the default *communications* microphone (what JustMute
    ///   should hotkey, matching the Windows "Default communication device").
    /// * `eConsole` — the default *console* (multimedia) microphone.
    pub fn default_capture_device(&self, role: ERole) -> Result<IMMDevice> {
        // SAFETY: eCapture is the capture dataflow; role is eConsole or eCommunications.
        unsafe { self.enumerator.GetDefaultAudioEndpoint(eCapture, role) }
    }

    /// Default capture endpoint plus its friendly name and current mute state.
    pub fn default_capture_endpoint(&self, role: ERole) -> Result<EndpointInfo> {
        let device = self.default_capture_device(role)?;
        Ok(probe_endpoint(&device))
    }
}

/// Reads the endpoint ID string (`IMMDevice::GetId`).
///
/// `GetId` returns a `PWSTR` allocated with `CoTaskMemAlloc`; it is copied into a
/// `String` and then freed with `CoTaskMemFree`.
pub fn device_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: device is a live IMMDevice; GetId's out string is CoTaskMem-allocated
    // and is freed exactly once below, after copying.
    unsafe {
        let raw: PWSTR = device.GetId()?;
        if raw.is_null() {
            return Err(Error::new(
                E_FAIL,
                "IMMDevice::GetId returned a null string",
            ));
        }
        let converted = raw.to_string();
        CoTaskMemFree(Some(raw.0 as *const c_void));
        converted.map_err(|err| {
            Error::new(
                E_FAIL,
                format!("IMMDevice::GetId returned invalid UTF-16: {err}"),
            )
        })
    }
}

/// Opens the device property store read-only:
/// `IMMDevice::OpenPropertyStore(STGM_READ)` → `IPropertyStore`.
pub fn open_property_store(device: &IMMDevice) -> Result<IPropertyStore> {
    // SAFETY: STGM_READ requests read-only access; no value is written.
    unsafe { device.OpenPropertyStore(STGM_READ) }
}

/// Reads `PKEY_Device_FriendlyName` as a Rust `String`.
///
/// Path: `IMMDevice::OpenPropertyStore(STGM_READ)` → `IPropertyStore::GetValue(
/// &PKEY_Device_FriendlyName)` → `PROPVARIANT` → `BSTR` (via `PropVariantToBSTR`,
/// which handles `VT_LPWSTR` as well as `VT_BSTR`) → `String`.
///
/// In `windows` 0.62.2 `PKEY_Device_FriendlyName` is exported by
/// `windows::Win32::Devices::FunctionDiscovery`, not by
/// `windows::Win32::UI::Shell::PropertiesSystem`.
pub fn friendly_name(device: &IMMDevice) -> Result<String> {
    // SAFETY: the returned PROPVARIANT is owned by us and its Drop impl calls
    // PropVariantClear; BSTR::try_from copies the string out.
    unsafe {
        let store: IPropertyStore = device.OpenPropertyStore(STGM_READ)?;
        let value = store.GetValue(&PKEY_Device_FriendlyName)?;
        // `PROPVARIANT` implements `Display` as well, but silently yields an empty
        // string when the variant is not string-like; BSTR::try_from surfaces the
        // HRESULT instead.
        let bstr: BSTR = BSTR::try_from(&value)?;
        Ok(bstr.to_string())
    }
}

/// Activates `IAudioEndpointVolume` on a capture endpoint:
/// `IMMDevice::Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)`.
pub fn endpoint_volume(device: &IMMDevice) -> Result<IAudioEndpointVolume> {
    // SAFETY: IAudioEndpointVolume is the documented activation interface for an
    // audio endpoint; no activation parameters are required (pass NULL).
    unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
}

/// Reads the mute state of an activated endpoint volume interface.
///
/// `IAudioEndpointVolume::GetMute` in windows 0.62.2 is:
/// `pub unsafe fn GetMute(&self) -> windows::core::Result<windows::core::BOOL>`.
/// `BOOL` is a transparent `i32` wrapper (`BOOL(0)` false, non-zero true), **not**
/// Rust `bool`; `.as_bool()` converts it.
pub fn get_mute(volume: &IAudioEndpointVolume) -> Result<BOOL> {
    // SAFETY: volume is a live COM interface pointer.
    unsafe { volume.GetMute() }
}

/// Convenience: read `GetMute` as a Rust bool for a device.
pub fn endpoint_muted(device: &IMMDevice) -> Result<bool> {
    let volume = endpoint_volume(device)?;
    Ok(get_mute(&volume)?.as_bool())
}

/// Writes the mute state on an already-activated endpoint volume interface.
///
/// **FOR REFERENCE / COMPILE-CHECK ONLY — the probe never calls this.**
///
/// `IAudioEndpointVolume::SetMute` in windows 0.62.2 is:
/// `pub unsafe fn SetMute(&self, bmute: bool, pguideventcontext: *const GUID) -> Result<()>`.
/// Note the differences from `GetMute`:
/// * the input is a Rust `bool` (windows converts it to `BOOL` internally);
/// * the event context is a raw `*const GUID`, **not** `Option<*const GUID>`.
///   Pass `std::ptr::null()` for "no event context" (the usual choice for a
///   hotkey/UI-initiated change) or `&event_guid` to identify the caller in
///   `IAudioEndpointVolumeCallback::OnNotify` (`guidEventContext`).
///
/// # Safety note
/// This changes system audio state. Do not call it from the read-only probe.
pub fn set_mute(volume: &IAudioEndpointVolume, muted: bool) -> Result<()> {
    // SAFETY: caller owns a live IAudioEndpointVolume; NULL event context is allowed.
    unsafe { volume.SetMute(muted, ptr::null()) }
}

/// Convenience: set mute for a device. **FOR REFERENCE / COMPILE-CHECK ONLY — the
/// probe never calls this.**
pub fn set_endpoint_mute(device: &IMMDevice, muted: bool) -> Result<()> {
    let volume = endpoint_volume(device)?;
    set_mute(&volume, muted)
}

/// Takes a read-only snapshot of a device: id, friendly name and mute state.
///
/// Individual failures are captured in the returned struct rather than aborting
/// the whole enumeration.
pub fn probe_endpoint(device: &IMMDevice) -> EndpointInfo {
    let id = device_id(device).unwrap_or_else(|err| format!("<error: {err}>"));
    let friendly_name = friendly_name(device).unwrap_or_else(|err| format!("<error: {err}>"));
    let (muted, mute_raw, mute_error) = match endpoint_mute_snapshot(device) {
        Ok((raw, muted)) => (Some(muted), Some(raw), None),
        Err(err) => (None, None, Some(format_error(&err))),
    };
    EndpointInfo {
        id,
        friendly_name,
        muted,
        mute_raw,
        mute_error,
    }
}

fn endpoint_mute_snapshot(device: &IMMDevice) -> Result<(i32, bool)> {
    let volume = endpoint_volume(device)?;
    let raw = get_mute(&volume)?;
    Ok((raw.0, raw.as_bool()))
}

/// Formats a `windows::core::Error` together with its HRESULT code.
pub fn format_error(err: &Error) -> String {
    format!("{err} (HRESULT 0x{:08X})", err.code().0)
}

/// Human-readable name for the two capture roles used by JustMute.
pub fn role_label(role: ERole) -> &'static str {
    if role == eCommunications {
        "eCommunications"
    } else if role == eConsole {
        "eConsole"
    } else {
        "eRole(other)"
    }
}
