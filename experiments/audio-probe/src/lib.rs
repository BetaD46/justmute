//! JustMute audio probe library.
//!
//! Built against `windows = "=0.62.2"`.
//!
//! * [`audio_probe`] — read-only enumeration of Core Audio capture endpoints, friendly
//!   name lookup, default-endpoint lookup and `GetMute` checks. It also contains the
//!   compile-checked `SetMute` wrapper, which the probe binary and tests never call.
//! * [`volume_callback`] — a compilable `IAudioEndpointVolumeCallback` example that
//!   forwards `OnNotify` to an `HWND` via `PostMessageW`. It is never registered with
//!   Core Audio by the probe.

pub mod audio_probe;
pub mod volume_callback;
