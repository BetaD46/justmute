//! CLI for the JustMute floating badge renderer prototype.
//!
//! * `--render-preview` — render the review set into `preview/` (default).
//! * `--render-one --state muted --out file.png [--scale 2.0] [--pulse 0.4] [--hover]`
//! * `--self-check` — run invariant checks against the live renderer.
//! * `--window-demo [--seconds N]` — optional UpdateLayeredWindow integration demo.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use overlay_demo::preview::{render_preview_set, to_rgba_straight, write_png};
use overlay_demo::render::{
    BadgeRenderer, BadgeState, LevelVisualization, OverlayTheme, LOGICAL_HEIGHT, LOGICAL_WIDTH,
    MAX_SCALE, MIN_SCALE,
};

const HELP: &str = "\
overlay-demo — JustMute native floating badge renderer (Direct2D + DirectWrite + WIC)

USAGE
  overlay-demo --render-preview [--out-dir <DIR>]
      Render the full review set (default dir: <crate>/preview):
      muted.png live.png error.png        straight RGBA, 2x (440x136)
      1x-muted.png 1x-live.png 1x-error.png   straight RGBA, 1x (220x68)
      composited-<state>.png              badge over a light desktop scene (640x200)
      showcase.png                        dark | light backdrop, 3 states (960x540)
      variants.png                        pulse / hover variants (960x644)
      scales.png                          DPI 1.0 / 1.25 / 1.5 / 2.0 (1460x200)
      themes-{dark,light}.png             Midnight/Daylight/Aurora x 3 states
      levels-{dark,light}.png             loudness 0/.25/.5/.75/1 x 3 themes
      level-modes-{dark,light}.png        Off/Halo/Fill/Both at level 0.65
      radii-{dark,light}.png              radius 0/6/12/22/25 DIP x 3 themes at level .55

  overlay-demo --render-one --state muted|live|error --out <FILE.png>
               [--scale 2.0] [--pulse 0.0] [--hover]
               [--theme midnight|daylight|aurora] [--corner-radius 12.0]
               [--level 0.0]
               [--level-mode off|halo|fill|both]

  overlay-demo --self-check
      Check dimensions, alpha invariants, margins, accent pixels, pulse/hover deltas.

  overlay-demo --window-demo [--state muted|live|error] [--seconds N]
      Optional minimal Win32 layered window using UpdateLayeredWindow.
      Left click cycles state, right click / Esc closes. (No window when omitted.)

  overlay-demo --help
";

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn default_preview_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("preview")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || has_flag(args, "--help") || has_flag(args, "-h") {
        print!("{HELP}");
        return Ok(());
    }

    if has_flag(args, "--render-preview") {
        let out_dir = arg_value(args, "--out-dir")
            .map(PathBuf::from)
            .unwrap_or_else(default_preview_dir);
        let renderer = BadgeRenderer::new().map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        let files = render_preview_set(&renderer, &out_dir)?;
        let elapsed = t0.elapsed();
        println!(
            "font: {} | renderer: Direct2D + DirectWrite + WIC (native) | wrote {} files in {:.1} ms",
            renderer.font_family(),
            files.len(),
            elapsed.as_secs_f64() * 1000.0
        );
        println!("output dir: {}", out_dir.display());
        for f in &files {
            println!(
                "  {:<24} {:>4}x{:<4} {}",
                f.path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                f.width,
                f.height,
                f.note
            );
        }
        return Ok(());
    }

    if has_flag(args, "--render-one") {
        let state_name =
            arg_value(args, "--state").ok_or("--render-one requires --state muted|live|error")?;
        let state = BadgeState::from_key(&state_name)
            .ok_or_else(|| format!("unknown state: {state_name}"))?;
        let out = PathBuf::from(
            arg_value(args, "--out").ok_or("--render-one requires --out <FILE.png>")?,
        );
        let scale: f32 = arg_value(args, "--scale")
            .unwrap_or_else(|| "2.0".into())
            .parse()
            .map_err(|_| "invalid --scale")?;
        let pulse: f32 = arg_value(args, "--pulse")
            .unwrap_or_else(|| "0.0".into())
            .parse()
            .map_err(|_| "invalid --pulse")?;
        let hover = has_flag(args, "--hover");
        let theme = arg_value(args, "--theme")
            .map(|name| {
                OverlayTheme::from_key(&name).ok_or_else(|| format!("unknown theme: {name}"))
            })
            .transpose()?
            .unwrap_or(OverlayTheme::Midnight);
        let corner_radius: f32 = arg_value(args, "--corner-radius")
            .map(|value| value.parse::<f32>().map_err(|_| "invalid --corner-radius"))
            .transpose()?
            .unwrap_or_else(|| theme.body_radius());
        let level: f32 = arg_value(args, "--level")
            .unwrap_or_else(|| "0.0".into())
            .parse()
            .map_err(|_| "invalid --level")?;
        let level_mode = arg_value(args, "--level-mode")
            .map(|name| {
                LevelVisualization::from_key(&name)
                    .ok_or_else(|| format!("unknown level mode: {name}"))
            })
            .transpose()?
            .unwrap_or(LevelVisualization::Both);
        let renderer = BadgeRenderer::new().map_err(|e| e.to_string())?;
        let result = renderer
            .render_scene(
                state,
                scale,
                pulse,
                hover,
                theme,
                corner_radius,
                level,
                level_mode,
            )
            .map_err(|e| e.to_string())?;
        let rgba = to_rgba_straight(&result);
        write_png(&out, &rgba, result.width, result.height)?;
        println!(
            "wrote {} ({}x{}, scale {:.2}, pulse {:.2}, hover {}, theme {}, radius {:.1}, level {:.2}, mode {}, font {})",
            out.display(),
            result.width,
            result.height,
            result.scale,
            result.pulse,
            result.hover,
            result.theme.key(),
            result.corner_radius,
            result.level,
            result.level_style.key(),
            renderer.font_family()
        );
        return Ok(());
    }

    if has_flag(args, "--self-check") {
        return self_check();
    }

    if has_flag(args, "--window-demo") {
        return window_demo(args);
    }

    Err(format!("unknown arguments: {}\n\n{HELP}", args.join(" ")))
}

// ---------------------------------------------------------------------------
// Self check
// ---------------------------------------------------------------------------

fn self_check() -> Result<(), String> {
    let renderer = BadgeRenderer::new().map_err(|e| e.to_string())?;
    println!("renderer: Direct2D + DirectWrite + WIC");
    println!("font resolved: {}", renderer.font_family());
    let mut failures = 0usize;
    let mut check = |name: &str, ok: bool, detail: String| {
        println!("  [{}] {name}: {detail}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            failures += 1;
        }
    };

    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let expected_w = (LOGICAL_WIDTH * scale).round() as u32;
        let expected_h = (LOGICAL_HEIGHT * scale).round() as u32;
        for state in BadgeState::ALL {
            let r = renderer
                .render(state, scale, 0.0, false)
                .map_err(|e| e.to_string())?;
            let len_ok = r.bgra_premultiplied.len() == (r.width * r.height * 4) as usize;
            check(
                &format!("{}/{} dims+buffer", state.key(), scale),
                len_ok && r.width == expected_w && r.height == expected_h,
                format!(
                    "{}x{}, {} bytes",
                    r.width,
                    r.height,
                    r.bgra_premultiplied.len()
                ),
            );
            let premul_ok = r
                .bgra_premultiplied
                .chunks_exact(4)
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
            check(
                &format!("{}/{} premultiplied invariant", state.key(), scale),
                premul_ok,
                "B,G,R <= A for all pixels".into(),
            );
            // outermost ring fully transparent
            let mut ring_max = 0u8;
            for x in 0..r.width {
                ring_max = ring_max
                    .max(r.pixel(x, 0).unwrap()[3])
                    .max(r.pixel(x, r.height - 1).unwrap()[3]);
            }
            for y in 0..r.height {
                ring_max = ring_max
                    .max(r.pixel(0, y).unwrap()[3])
                    .max(r.pixel(r.width - 1, y).unwrap()[3]);
            }
            check(
                &format!("{}/{} transparent safety ring", state.key(), scale),
                ring_max == 0,
                format!("max alpha on outermost ring = {ring_max}"),
            );
            // interior (below the glass sheen, right of all glyphs): ~94 % alpha and #14171D
            let px = ((193.0 * scale) as u32).min(r.width - 1); // logical x 193, right padding area
            let py = ((44.0 * scale) as u32).min(r.height - 1); // logical y 44, below the sheen
            let p = r.pixel(px.min(r.width - 1), py.min(r.height - 1)).unwrap();
            let a = p[3] as i32;
            let a_ok = (a - 240).abs() <= 3;
            // premultiplied BGRA: B = 29*0.94 ≈ 27, G = 23*0.94 ≈ 22, R = 20*0.94 ≈ 19
            let rgb_ok = (p[0] as i32 - 27).abs() <= 2
                && (p[1] as i32 - 22).abs() <= 2
                && (p[2] as i32 - 19).abs() <= 2;
            check(
                &format!("{}/{} pill fill (#14171D @ 94%)", state.key(), scale),
                a_ok && rgb_ok,
                format!("sample ({px},{py}) premul BGRA = {:?} -> alpha {:.1}%, straight approx #{:02X}{:02X}{:02X}", p, a as f32 / 2.55, p[2], p[1], p[0]),
            );
        }
    }

    // Accent presence per state (2x): icon ink must contain the exact accent hue family.
    for state in BadgeState::ALL {
        let r = renderer
            .render(state, 2.0, 0.0, false)
            .map_err(|e| e.to_string())?;
        let accent = state.accent();
        let mut count = 0usize;
        for y in 0..r.height {
            for x in 0..r.width {
                let p = r.pixel(x, y).unwrap();
                if p[3] > 150
                    && (p[2] as i32 - accent[0] as i32).abs() <= 6
                    && (p[1] as i32 - accent[1] as i32).abs() <= 6
                    && (p[0] as i32 - accent[2] as i32).abs() <= 6
                {
                    count += 1;
                }
            }
        }
        check(
            &format!("{} accent pixels", state.key()),
            count > 250,
            format!(
                "{count} opaque pixels near #{:02X}{:02X}{:02X}",
                accent[0], accent[1], accent[2]
            ),
        );
    }

    // pulse / hover must change the output; pulse=0 + hover=false is the baseline.
    let base = renderer
        .render(BadgeState::Muted, 2.0, 0.0, false)
        .map_err(|e| e.to_string())?;
    let pulsed = renderer
        .render(BadgeState::Muted, 2.0, 1.0, false)
        .map_err(|e| e.to_string())?;
    let hovered = renderer
        .render(BadgeState::Muted, 2.0, 0.0, true)
        .map_err(|e| e.to_string())?;
    let diff = |a: &overlay_demo::RenderResult, b: &overlay_demo::RenderResult| -> usize {
        a.bgra_premultiplied
            .iter()
            .zip(&b.bgra_premultiplied)
            .filter(|(x, y)| x != y)
            .count()
    };
    check(
        "pulse=1 changes output",
        diff(&base, &pulsed) > 500,
        format!("{} differing bytes (2x)", diff(&base, &pulsed)),
    );
    check(
        "hover changes output",
        diff(&base, &hovered) > 500,
        format!("{} differing bytes (2x)", diff(&base, &hovered)),
    );
    let again = renderer
        .render(BadgeState::Muted, 2.0, 0.0, false)
        .map_err(|e| e.to_string())?;
    check(
        "deterministic re-render",
        base.bgra_premultiplied == again.bgra_premultiplied,
        "byte-identical".into(),
    );
    let p0 = renderer
        .render(BadgeState::Live, 2.0, 0.0, true)
        .map_err(|e| e.to_string())?;
    let pclamped = renderer
        .render(BadgeState::Live, 2.0, -3.0, true)
        .map_err(|e| e.to_string())?;
    check(
        "pulse clamped to 0",
        p0.bgra_premultiplied == pclamped.bgra_premultiplied,
        "negative pulse equals 0".into(),
    );
    let bad = renderer.render(BadgeState::Muted, 0.5, 0.0, false);
    check(
        "scale rejected below 1.0",
        bad.is_err(),
        format!("{:?}", bad.err().map(|e| e.stage())),
    );
    let bad = renderer.render(BadgeState::Muted, 9.0, 0.0, false);
    check(
        "scale rejected above 4.0",
        bad.is_err(),
        format!("{:?}", bad.err().map(|e| e.stage())),
    );

    // --- themes: every state renders safely with the smaller-radius palettes ---
    for theme in OverlayTheme::ALL {
        for state in BadgeState::ALL {
            let r = renderer
                .render_scene(
                    state,
                    2.0,
                    0.0,
                    false,
                    theme,
                    theme.body_radius(),
                    0.0,
                    LevelVisualization::Both,
                )
                .map_err(|e| e.to_string())?;
            let premul_ok = r
                .bgra_premultiplied
                .chunks_exact(4)
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
            let mut ring_max = 0u8;
            for x in 0..r.width {
                ring_max = ring_max
                    .max(r.pixel(x, 0).unwrap()[3])
                    .max(r.pixel(x, r.height - 1).unwrap()[3]);
            }
            for y in 0..r.height {
                ring_max = ring_max
                    .max(r.pixel(0, y).unwrap()[3])
                    .max(r.pixel(r.width - 1, y).unwrap()[3]);
            }
            check(
                &format!("theme {}/{} safety", theme.key(), state.key()),
                premul_ok && ring_max == 0 && r.width == 440 && r.height == 136 && r.theme == theme,
                format!(
                    "premul={premul_ok}, ring max={ring_max}, {}x{}",
                    r.width, r.height
                ),
            );
        }
    }

    // --- loudness: mode Off equals a silent frame, and fill/halo visibly react ---
    for theme in [
        OverlayTheme::Midnight,
        OverlayTheme::Daylight,
        OverlayTheme::Aurora,
    ] {
        let silent = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                0.0,
                LevelVisualization::Both,
            )
            .map_err(|e| e.to_string())?;
        let hidden = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                0.9,
                LevelVisualization::Off,
            )
            .map_err(|e| e.to_string())?;
        let both = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                0.9,
                LevelVisualization::Both,
            )
            .map_err(|e| e.to_string())?;
        let halo = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                0.9,
                LevelVisualization::Halo,
            )
            .map_err(|e| e.to_string())?;
        let fill = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                0.9,
                LevelVisualization::Fill,
            )
            .map_err(|e| e.to_string())?;
        check(
            &format!("{} level Off is silent baseline", theme.key()),
            hidden.bgra_premultiplied == silent.bgra_premultiplied,
            "Off ignores level 0.9 and is byte-identical to level 0".into(),
        );
        check(
            &format!("{} level 0.9 changes frame", theme.key()),
            diff(&silent, &both) > 2000,
            format!("{} differing bytes vs silent", diff(&silent, &both)),
        );
        check(
            &format!("{} halo and fill are distinct", theme.key()),
            diff(&halo, &fill) > 2000 && diff(&halo, &both) > 1000 && diff(&fill, &both) > 1000,
            format!(
                "halo/fill={}, halo/both={}, fill/both={}",
                diff(&halo, &fill),
                diff(&halo, &both),
                diff(&fill, &both)
            ),
        );
        let quiet = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                0.25,
                LevelVisualization::Both,
            )
            .map_err(|e| e.to_string())?;
        let loud = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                theme,
                theme.body_radius(),
                1.0,
                LevelVisualization::Both,
            )
            .map_err(|e| e.to_string())?;
        // Mean alpha inside the pill rises with the fill proportion.
        let mean_pill_alpha = |r: &overlay_demo::RenderResult| -> f64 {
            let mut sum = 0u64;
            let mut n = 0u64;
            for y in 16..(r.height - 16) {
                for x in 20..(r.width - 20) {
                    sum += r.pixel(x, y).unwrap()[3] as u64;
                    n += 1;
                }
            }
            sum as f64 / n as f64
        };
        check(
            &format!("{} level 0.25 < 1.0 growth", theme.key()),
            mean_pill_alpha(&quiet) < mean_pill_alpha(&loud) - 1.0,
            format!(
                "mean alpha quiet={:.1}, loud={:.1}",
                mean_pill_alpha(&quiet),
                mean_pill_alpha(&loud)
            ),
        );
    }

    // --- adjustable corner radius: clamp, render metadata, visible difference ---
    let radius_cases = [0.0f32, 6.0, 12.0, 22.0, 25.0];
    let mut radius_diffs = Vec::new();
    for radius in radius_cases {
        let r = renderer
            .render_scene(
                BadgeState::Live,
                2.0,
                0.0,
                false,
                OverlayTheme::Daylight,
                radius,
                0.55,
                LevelVisualization::Both,
            )
            .map_err(|e| e.to_string())?;
        check(
            &format!("radius {radius:.0} metadata"),
            (r.corner_radius - radius).abs() < 0.001,
            format!("effective radius = {:.2}", r.corner_radius),
        );
        radius_diffs.push(r);
    }
    check(
        "radius 0 and 25 visibly differ",
        diff(&radius_diffs[0], &radius_diffs[4]) > 5000,
        format!(
            "{} differing bytes",
            diff(&radius_diffs[0], &radius_diffs[4])
        ),
    );
    let below = renderer
        .render_scene(
            BadgeState::Live,
            2.0,
            0.0,
            false,
            OverlayTheme::Daylight,
            -5.0,
            0.0,
            LevelVisualization::Off,
        )
        .map_err(|e| e.to_string())?;
    let above = renderer
        .render_scene(
            BadgeState::Live,
            2.0,
            0.0,
            false,
            OverlayTheme::Aurora,
            99.0,
            0.0,
            LevelVisualization::Off,
        )
        .map_err(|e| e.to_string())?;
    let nan = renderer
        .render_scene(
            BadgeState::Live,
            2.0,
            0.0,
            false,
            OverlayTheme::Aurora,
            f32::NAN,
            0.0,
            LevelVisualization::Off,
        )
        .map_err(|e| e.to_string())?;
    check(
        "radius clamps to 0..=25 and NaN falls back to theme default",
        below.corner_radius == 0.0
            && above.corner_radius == 25.0
            && (nan.corner_radius - OverlayTheme::Aurora.body_radius()).abs() < 0.001,
        format!(
            "-5 -> {}, 99 -> {}, NaN -> {}",
            below.corner_radius, above.corner_radius, nan.corner_radius
        ),
    );

    // --- fill containment: at every tested radius/level the loudness fill must
    //     be byte-identical to the no-fill baseline everywhere outside the pill.
    //     This is the regression test for the old Midnight bug: a narrow fill
    //     limited its own corner radii by fill_width/2, making its left corners
    //     rounder than the outer 22 DIP frame and poking outside it.
    let body_sdf = |px: f32, py: f32, radius: f32| -> f32 {
        let qx = (px - 110.0).abs() - (102.0 - radius);
        let qy = (py - 32.0).abs() - (25.0 - radius);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        outside + qx.max(qy).min(0.0) - radius
    };
    for theme in [
        OverlayTheme::Midnight,
        OverlayTheme::Daylight,
        OverlayTheme::Aurora,
    ] {
        let mut violations = 0usize;
        let mut worst_outside = 0.0f32;
        let mut changed_pairs = 0usize;
        let mut pairs = 0usize;
        for radius in radius_cases {
            for level in [0.08f32, 0.20, 0.50, 1.0] {
                pairs += 1;
                let baseline = renderer
                    .render_scene(
                        BadgeState::Live,
                        2.0,
                        0.0,
                        false,
                        theme,
                        radius,
                        0.0,
                        LevelVisualization::Off,
                    )
                    .map_err(|e| e.to_string())?;
                let filled = renderer
                    .render_scene(
                        BadgeState::Live,
                        2.0,
                        0.0,
                        false,
                        theme,
                        radius,
                        level,
                        LevelVisualization::Fill,
                    )
                    .map_err(|e| e.to_string())?;
                if diff(&baseline, &filled) > 200 {
                    changed_pairs += 1;
                }
                for y in 0..baseline.height {
                    for x in 0..baseline.width {
                        let px = (x as f32 + 0.5) / 2.0;
                        let py = (y as f32 + 0.5) / 2.0;
                        let d = body_sdf(px, py, radius);
                        if d <= 0.60 {
                            continue;
                        }
                        let i = ((y * baseline.width + x) * 4) as usize;
                        if baseline.bgra_premultiplied[i..i + 4]
                            != filled.bgra_premultiplied[i..i + 4]
                        {
                            violations += 1;
                            worst_outside = worst_outside.max(d);
                        }
                    }
                }
            }
        }
        check(
            &format!("{} fill stays inside outer silhouette", theme.key()),
            violations == 0 && changed_pairs == pairs,
            format!(
                "pairs={pairs}, pairs-with-fill={changed_pairs}, outside-pixel violations={violations}, worst outside={worst_outside:.2} DIP"
            ),
        );
    }

    // Render timing at 2x (average of 30 frames).
    let t0 = Instant::now();
    for _ in 0..30 {
        let _ = renderer
            .render(BadgeState::Live, 2.0, 0.3, false)
            .map_err(|e| e.to_string())?;
    }
    let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / 30.0;
    println!("  render time @2x: {:.2} ms/frame (average of 30)", avg_ms);
    println!("supported scale range: {}..={}", MIN_SCALE, MAX_SCALE);

    if failures == 0 {
        println!("SELF-CHECK PASSED");
        Ok(())
    } else {
        Err(format!("{failures} self-check(s) failed"))
    }
}

// ---------------------------------------------------------------------------
// Optional UpdateLayeredWindow demo
// ---------------------------------------------------------------------------

fn window_demo(args: &[String]) -> Result<(), String> {
    let initial = arg_value(args, "--state")
        .and_then(|s| BadgeState::from_key(&s))
        .unwrap_or(BadgeState::Muted);
    let seconds: f32 = arg_value(args, "--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    overlay_demo::window_demo::run(initial, seconds)
}
