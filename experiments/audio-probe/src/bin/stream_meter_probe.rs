//! Dev probe: open a shared-mode capture stream, keep it alive for N seconds,
//! and print the endpoint peak meter. Verifies that the endpoint meter reports
//! microphone loudness while JustMute's own capture stream is active.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use justmute_audio_probe::audio_probe::ComGuard;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

fn main() {
    if let Err(e) = run() {
        eprintln!("stream-meter-probe failed: {e}");
        std::process::exit(1);
    }
}

fn run() -> windows::core::Result<()> {
    let _com = ComGuard::init_mta()?;
    let seconds: f32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(4.0);
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let device = unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, windows::Win32::Media::Audio::eConsole))?
    };
    let meter: IAudioMeterInformation = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let format = unsafe { client.GetMixFormat()? };
    let init = unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            2_000_000,
            0,
            format,
            None,
        )
    };
    unsafe { CoTaskMemFree(Some(format as *const c_void)) };
    init?;
    unsafe { client.Start()? };
    println!("capture stream started; sampling {seconds:.1}s");
    let start = Instant::now();
    let mut last_max = 0.0f32;
    while start.elapsed() < Duration::from_secs_f32(seconds) {
        match unsafe { meter.GetPeakValue() } {
            Ok(v) => {
                last_max = last_max.max(v);
                println!("{:.2}s peak={v:.5}", start.elapsed().as_secs_f32());
            }
            Err(e) => {
                println!("GetPeakValue error: {e}");
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    unsafe {
        let _ = client.Stop();
    }
    println!("stream stopped; max={last_max:.5}");
    Ok(())
}
