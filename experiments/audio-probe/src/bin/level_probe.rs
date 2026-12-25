//! Local dev probe: print the default capture endpoint's IAudioMeterInformation
//! peak level once per 100 ms. Read-only: it never calls SetMute or starts a stream.

use std::time::{Duration, Instant};

use justmute_audio_probe::audio_probe::ComGuard;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

fn main() {
    let _com = match ComGuard::init_mta() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("COM init failed: {e}");
            std::process::exit(1);
        }
    };
    let seconds: f32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(6.0);
    let result = run(seconds);
    if let Err(e) = result {
        eprintln!("level-probe failed: {e}");
        std::process::exit(1);
    }
}

fn run(seconds: f32) -> windows::core::Result<()> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let device = unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, windows::Win32::Media::Audio::eConsole))?
    };
    let meter: IAudioMeterInformation = unsafe { device.Activate(CLSCTX_ALL, None)? };
    println!("IAudioMeterInformation activated; sampling for {seconds:.1}s");
    let start = Instant::now();
    let mut last_max = 0.0f32;
    let mut count = 0usize;
    while start.elapsed() < Duration::from_secs_f32(seconds) {
        match unsafe { meter.GetPeakValue() } {
            Ok(v) => {
                last_max = last_max.max(v);
                count += 1;
                println!("{:.2}s peak={v:.5}", start.elapsed().as_secs_f32());
            }
            Err(e) => {
                println!("GetPeakValue error: {e}");
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("samples={count} max={last_max:.5}");
    Ok(())
}
