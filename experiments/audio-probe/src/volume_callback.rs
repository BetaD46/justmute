//! Compilable `IAudioEndpointVolumeCallback` example for `windows` 0.62.2.
//!
//! **The probe never registers this callback** (`RegisterControlChangeNotify` is not
//! called anywhere). The module only compile-checks the `#[implement]` pattern and
//! `PostMessageW` forwarding so the real JustMute app can copy it.
//!
//! Correct pattern in windows 0.62:
//!
//! * annotate the plain struct with `#[windows::core::implement(IAudioEndpointVolumeCallback)]`;
//! * the macro generates a `VolumeCallback_Impl` type that derefs to `VolumeCallback`;
//! * implement the trait for the **generated** type:
//!   `impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl`;
//! * `OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()>` is a
//!   safe trait method; the pointer is only valid for the duration of the call, so
//!   copy out what you need (`bMuted`, `fMasterVolume`, `guidEventContext`).
//!
//! Registration in the real app (not done here):
//!
//! ```ignore
//! let callback: IAudioEndpointVolumeCallback = VolumeCallback::new(hwnd).into();
//! volume.RegisterControlChangeNotify(&callback)?;
//! // Keep `callback` alive; later:
//! volume.UnregisterControlChangeNotify(&callback)?;
//! ```

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{implement, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::AUDIO_VOLUME_NOTIFICATION_DATA;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Private window message posted to the owner `HWND` when the endpoint mute state
/// (or any other endpoint volume property) changes. `wParam` = `bool` mute state
/// (0 or 1); `lParam` = 0 (change notifications are coalesced; re-read `GetMute`).
pub const WM_JUSTMUTE_VOLUME_CHANGED: u32 = WM_APP + 0x4A4D;

/// Owner-window callback object. The `HWND` is stored as an `isize` in an atomic so
/// the generated agile COM object stays `Send + Sync`; `PostMessageW` itself is
/// thread-safe and is the only cross-thread action performed.
#[implement(IAudioEndpointVolumeCallback)]
pub struct VolumeCallback {
    hwnd: AtomicIsize,
}

impl VolumeCallback {
    /// `hwnd` is the window that should receive [`WM_JUSTMUTE_VOLUME_CHANGED`].
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd: AtomicIsize::new(hwnd.0 as isize),
        }
    }
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    // `IAudioEndpointVolumeCallback_Impl::OnNotify` is generated as a *safe* trait
    // method even though COM passes a raw pointer. Core Audio guarantees `pnotify`
    // is valid for the duration of the call, so dereferencing it here is sound.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // The pointer is optional in practice; guard against NULL and never retain it.
        if pnotify.is_null() {
            return Ok(());
        }
        // SAFETY: Core Audio guarantees pnotify is valid for the duration of OnNotify.
        let muted = unsafe { (*pnotify).bMuted.as_bool() };

        // Deref through the generated `_Impl` type reaches `VolumeCallback::hwnd`.
        let raw_hwnd = self.hwnd.load(Ordering::Relaxed);
        if raw_hwnd != 0 {
            let hwnd = HWND(raw_hwnd as *mut c_void);
            // Fire-and-forget: PostMessageW never blocks in the audio callback thread.
            // A closed window makes PostMessageW fail; there is nothing useful to do
            // in a COM callback, so the error is deliberately ignored.
            // SAFETY: hwnd is a plain window handle owned by the UI thread.
            let _ = unsafe {
                PostMessageW(
                    Some(hwnd),
                    WM_JUSTMUTE_VOLUME_CHANGED,
                    WPARAM(muted as usize),
                    LPARAM(0),
                )
            };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Constructs the COM object (no Core Audio registration!) and exercises OnNotify
    /// with a NULL HWND so nothing is posted anywhere.
    #[test]
    fn callback_object_is_constructible_and_handles_null_target() {
        let callback: IAudioEndpointVolumeCallback = VolumeCallback::new(HWND::default()).into();

        // A null notification pointer is tolerated.
        unsafe { callback.OnNotify(std::ptr::null_mut()) }
            .expect("null notification should be ignored");

        // A real notification is read and forwarded; with a NULL HWND the post is skipped.
        let mut data = AUDIO_VOLUME_NOTIFICATION_DATA {
            bMuted: true.into(),
            fMasterVolume: 0.5,
            ..Default::default()
        };
        unsafe { callback.OnNotify(&mut data) }.expect("notification should be handled");
    }

    /// End-to-end check of the forwarding pattern without registering with Core
    /// Audio: a hidden message-only window receives the posted
    /// `WM_JUSTMUTE_VOLUME_CHANGED` message and `wParam` carries the mute bit.
    #[test]
    fn callback_forwards_notification_to_hwnd_with_post_message() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, PeekMessageW, HWND_MESSAGE, MSG, PM_REMOVE,
            WINDOW_EX_STYLE, WINDOW_STYLE,
        };

        // Message-only window: no visible UI, belongs to this test thread only.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("justmute-audio-probe-callback-test"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .expect("create message-only window");

        let callback: IAudioEndpointVolumeCallback = VolumeCallback::new(hwnd).into();
        let mut data = AUDIO_VOLUME_NOTIFICATION_DATA {
            bMuted: true.into(),
            fMasterVolume: 0.25,
            ..Default::default()
        };
        unsafe { callback.OnNotify(&mut data) }.expect("OnNotify should post the message");

        let mut msg = MSG::default();
        let found = unsafe {
            PeekMessageW(
                &mut msg,
                Some(hwnd),
                WM_JUSTMUTE_VOLUME_CHANGED,
                WM_JUSTMUTE_VOLUME_CHANGED,
                PM_REMOVE,
            )
        };
        assert!(
            found.as_bool(),
            "WM_JUSTMUTE_VOLUME_CHANGED should have been posted to the HWND"
        );
        assert_eq!(msg.message, WM_JUSTMUTE_VOLUME_CHANGED);
        assert_eq!(msg.wParam.0, 1, "wParam should carry the muted flag");
        assert_eq!(msg.lParam.0, 0);

        unsafe { DestroyWindow(hwnd) }.expect("destroy message-only window");
    }
}
