//! Read-only Core Audio probe for JustMute.
//!
//! This binary **only observes**: it enumerates active capture endpoints, resolves
//! the default eCommunications / eConsole capture endpoints, reads friendly names and
//! calls `IAudioEndpointVolume::GetMute`. It never calls `SetMute` and never changes
//! any audio state.

use std::process::ExitCode;

use justmute_audio_probe::audio_probe::{
    format_error, probe_endpoint, role_label, AudioProbe, ComGuard, EndpointInfo,
};
use windows::Win32::Media::Audio::{eCommunications, eConsole, ERole};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("audio-probe: fatal error: {}", format_error(&err));
            ExitCode::FAILURE
        }
    }
}

fn run() -> windows::core::Result<()> {
    println!("=== JustMute Core Audio probe (read-only) ===");
    println!("windows crate: 0.62.2 (pinned in Cargo.toml)");
    println!("SetMute is NEVER called by this probe.\n");

    // `_com` MUST be declared before `probe` so the COM interfaces are dropped first.
    let _com = ComGuard::init_mta()?;
    let probe = AudioProbe::new()?;

    // Resolve defaults first so the active-endpoint listing can mark them.
    let default_communications = resolve_default(&probe, eCommunications);
    let default_console = resolve_default(&probe, eConsole);

    // ---------------------------------------------------------------- [1]
    println!("[1] Active capture endpoints: EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)");
    let devices = probe.active_capture_devices()?;
    println!("    count = {}", devices.len());
    let mut endpoints: Vec<EndpointInfo> = Vec::with_capacity(devices.len());
    for (index, device) in devices.iter().enumerate() {
        let info = probe_endpoint(device);
        println!("  #{}", index);
        print_endpoint_fields(&info, "      ");
        let mut roles: Vec<&str> = Vec::new();
        if default_communications
            .as_ref()
            .is_some_and(|d| d.id == info.id)
        {
            roles.push("default eCommunications");
        }
        if default_console.as_ref().is_some_and(|d| d.id == info.id) {
            roles.push("default eConsole");
        }
        let roles = if roles.is_empty() {
            "(none)".to_string()
        } else {
            roles.join(", ")
        };
        println!("      roles         : {roles}");
        endpoints.push(info);
    }

    // ---------------------------------------------------------------- [2]
    println!("\n[2] Default capture endpoints: GetDefaultAudioEndpoint(eCapture, role)");
    print_default(&probe, eCommunications, default_communications.as_ref());
    print_default(&probe, eConsole, default_console.as_ref());

    // ---------------------------------------------------------------- [3]
    println!("\n[3] Summary");
    let target = default_communications.as_ref();
    let target_name = target
        .map(|d| d.friendly_name.as_str())
        .unwrap_or("<unavailable>");
    let target_id = target.map(|d| d.id.as_str()).unwrap_or("<unavailable>");
    let target_listed = target.is_some_and(|t| endpoints.iter().any(|e| e.id == t.id));
    println!("    JustMute target = default communications capture endpoint");
    println!("      friendly name : {target_name}");
    println!("      id            : {target_id}");
    println!(
        "      mute state    : {}",
        describe_mute(
            target.and_then(|d| d.muted),
            target.and_then(|d| d.mute_raw)
        )
    );
    println!(
        "      present in active capture list: {}",
        if target_listed { "yes" } else { "no" }
    );
    if let (Some(comms), Some(console)) =
        (default_communications.as_ref(), default_console.as_ref())
    {
        println!(
            "    eCommunications == eConsole default endpoint: {}",
            if comms.id == console.id { "yes" } else { "no" }
        );
    }
    println!("    SetMute called by this probe: NO (read-only; no audio state was changed)");
    Ok(())
}

fn resolve_default(probe: &AudioProbe, role: ERole) -> Option<EndpointInfo> {
    match probe.default_capture_endpoint(role) {
        Ok(info) => Some(info),
        Err(err) => {
            // Printed in detail in section [2]; this keeps the listing tolerant.
            eprintln!(
                "audio-probe: GetDefaultAudioEndpoint(eCapture, {}) failed: {}",
                role_label(role),
                format_error(&err)
            );
            None
        }
    }
}

fn print_endpoint_fields(info: &EndpointInfo, indent: &str) {
    println!("{indent}id            : {}", info.id);
    println!("{indent}friendly name : {}", info.friendly_name);
    println!(
        "{indent}mute state    : {}",
        describe_mute(info.muted, info.mute_raw)
    );
    if let Some(err) = &info.mute_error {
        println!("{indent}mute error    : {err}");
    }
}

fn describe_mute(muted: Option<bool>, raw: Option<i32>) -> String {
    match (muted, raw) {
        (Some(true), Some(raw)) => format!("MUTED  (GetMute -> BOOL({raw}))"),
        (Some(false), Some(raw)) => format!("UNMUTED  (GetMute -> BOOL({raw}))"),
        (Some(true), None) => "MUTED".to_string(),
        (Some(false), None) => "UNMUTED".to_string(),
        (None, _) => "<unavailable>".to_string(),
    }
}

fn print_default(probe: &AudioProbe, role: ERole, resolved: Option<&EndpointInfo>) {
    println!("  role = {}:", role_label(role));
    match resolved {
        Some(info) => print_endpoint_fields(info, "      "),
        None => match probe.default_capture_device(role) {
            Ok(_) => println!("      <error: default device resolved but snapshot unavailable>"),
            Err(err) => println!("      ERROR: {}", format_error(&err)),
        },
    }
}
