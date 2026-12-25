//! Integration tests for the copy-ready renderer (no window, no PNG files needed).
//!
//! Run with: `cargo test --release`

use overlay_demo::preview::to_rgba_straight;
use overlay_demo::render::{
    BadgeRenderer, BadgeState, LOGICAL_HEIGHT, LOGICAL_WIDTH, MAX_SCALE, MIN_SCALE,
};

fn renderer() -> BadgeRenderer {
    BadgeRenderer::new().expect("BadgeRenderer::new (Direct2D + DirectWrite + WIC)")
}

fn sample_logical(r: &overlay_demo::RenderResult, x: f32, y: f32) -> [u8; 4] {
    let px = ((x * r.scale) as u32).min(r.width - 1);
    let py = ((y * r.scale) as u32).min(r.height - 1);
    r.pixel(px, py).unwrap()
}

#[test]
fn font_is_resolved_to_a_chinese_system_font() {
    let r = renderer();
    assert!(
        matches!(r.font_family(), "Microsoft YaHei UI" | "Microsoft YaHei"),
        "unexpected font: {}",
        r.font_family()
    );
}

#[test]
fn dpi_scales_produce_expected_dimensions_and_buffers() {
    let r = renderer();
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let expected = (
            (LOGICAL_WIDTH * scale).round() as u32,
            (LOGICAL_HEIGHT * scale).round() as u32,
        );
        for state in BadgeState::ALL {
            let out = r.render(state, scale, 0.0, false).expect("render");
            assert_eq!(
                (out.width, out.height),
                expected,
                "{} @ {scale}",
                state.key()
            );
            assert_eq!(
                out.bgra_premultiplied.len(),
                (out.width * out.height * 4) as usize
            );
            assert_eq!(out.state, state);
            assert_eq!(out.scale, scale);
        }
    }
    assert_eq!(
        r.render(BadgeState::Muted, 1.0, 0.0, false).unwrap().width,
        220
    );
    assert_eq!(
        r.render(BadgeState::Muted, 1.0, 0.0, false).unwrap().height,
        68
    );
    assert_eq!(
        r.render(BadgeState::Muted, 2.0, 0.0, false).unwrap().width,
        440
    );
    assert_eq!(
        r.render(BadgeState::Muted, 2.0, 0.0, false).unwrap().height,
        136
    );
}

#[test]
fn buffer_is_premultiplied_bgra_and_outer_ring_is_transparent() {
    let r = renderer();
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        for state in BadgeState::ALL {
            let out = r.render(state, scale, 0.0, false).unwrap();
            // Premultiplied invariant: every colour channel <= alpha.
            for p in out.bgra_premultiplied.chunks_exact(4) {
                assert!(
                    p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3],
                    "premul violation {p:?}"
                );
            }
            // Corners and the complete outermost pixel ring must be fully transparent.
            for (x, y) in [
                (0, 0),
                (out.width - 1, 0),
                (0, out.height - 1),
                (out.width - 1, out.height - 1),
            ] {
                assert_eq!(
                    out.pixel(x, y).unwrap()[3],
                    0,
                    "corner ({x},{y}) {state:?} @ {scale}"
                );
            }
            for x in 0..out.width {
                assert_eq!(out.pixel(x, 0).unwrap()[3], 0, "top ring x={x}");
                assert_eq!(
                    out.pixel(x, out.height - 1).unwrap()[3],
                    0,
                    "bottom ring x={x}"
                );
            }
            for y in 0..out.height {
                assert_eq!(out.pixel(0, y).unwrap()[3], 0, "left ring y={y}");
                assert_eq!(
                    out.pixel(out.width - 1, y).unwrap()[3],
                    0,
                    "right ring y={y}"
                );
            }
        }
    }
}

#[test]
fn pill_interior_is_14171d_at_about_94_percent_alpha() {
    let r = renderer();
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        for state in BadgeState::ALL {
            let out = r.render(state, scale, 0.0, false).unwrap();
            // Logical (193, 44): below the glass sheen, right of all glyphs, inside the pill.
            let p = sample_logical(&out, 193.0, 44.0);
            assert_eq!(p[3], 240, "interior alpha {state:?} @ {scale} (94.1%)");
            // Premultiplied BGR of #14171D at alpha 240: B=27, G=22, R=19.
            assert_eq!(
                [p[0], p[1], p[2]],
                [27, 22, 19],
                "interior premultiplied BGR {state:?} @ {scale}"
            );
            // PNG (straight alpha) form must be exactly #14171D as well.
            let rgba = to_rgba_straight(&out);
            let i = (((44.0 * scale) as u32) * out.width + ((193.0 * scale) as u32)) as usize * 4;
            assert_eq!(
                &rgba[i..i + 4],
                &[0x14, 0x17, 0x1D, 240],
                "straight RGBA {state:?} @ {scale}"
            );
        }
    }
}

#[test]
fn each_state_contains_its_accent_ink() {
    let r = renderer();
    for state in BadgeState::ALL {
        let out = r.render(state, 2.0, 0.0, false).unwrap();
        let accent = state.accent();
        let mut accent_px = 0usize;
        let mut icon_ink = 0usize;
        for y in 0..out.height {
            for x in 0..(150 * 2) {
                let p = out.pixel(x, y).unwrap();
                if p[3] > 150 {
                    icon_ink += 1;
                    let (b, g, rr) = (p[0] as i32, p[1] as i32, p[2] as i32);
                    if (rr - accent[0] as i32).abs() <= 6
                        && (g - accent[1] as i32).abs() <= 6
                        && (b - accent[2] as i32).abs() <= 6
                    {
                        accent_px += 1;
                    }
                }
            }
        }
        assert!(
            icon_ink > 300,
            "{state:?}: icon has too little ink ({icon_ink})"
        );
        assert!(
            accent_px > 250,
            "{state:?}: only {accent_px} pixels match accent #{:02X}{:02X}{:02X}",
            accent[0],
            accent[1],
            accent[2]
        );
    }
}

#[test]
fn text_ink_fits_inside_pill_with_padding() {
    let r = renderer();
    for state in BadgeState::ALL {
        let out = r.render(state, 2.0, 0.0, false).unwrap();
        // Text lives to the right of the icon cluster; detect its ink as bright,
        // high-alpha pixels below the sheen.
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (u32::MAX, 0u32, u32::MAX, 0u32);
        for y in 24..112 {
            for x in 140..430 {
                let p = out.pixel(x, y).unwrap();
                let lum = 0.2126 * p[2] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[0] as f32;
                if p[3] > 200 && lum > 95.0 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        // Logical coordinates: text starts at x≈75.5, ends before the right
        // padding; nothing reaches the border (logical x 212 / y 7..57).
        assert!(
            min_x as f32 / 2.0 >= 74.0,
            "{state:?}: text starts too far left ({})",
            min_x as f32 / 2.0
        );
        assert!(
            max_x as f32 / 2.0 <= 190.0,
            "{state:?}: text too wide ({} logical)",
            max_x as f32 / 2.0
        );
        assert!(
            min_y as f32 / 2.0 >= 13.0,
            "{state:?}: text too high ({})",
            min_y as f32 / 2.0
        );
        assert!(
            max_y as f32 / 2.0 <= 52.0,
            "{state:?}: text too low ({})",
            max_y as f32 / 2.0
        );
        // Subtitle is dimmer than the title but must still have visible ink.
        let mut subtitle_ink = 0usize;
        for y in 72..104 {
            for x in 140..380 {
                let p = out.pixel(x, y).unwrap();
                let lum = 0.2126 * p[2] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[0] as f32;
                if lum > 70.0 && p[3] > 200 {
                    subtitle_ink += 1;
                }
            }
        }
        assert!(
            subtitle_ink > 150,
            "{state:?}: subtitle ink is too faint ({subtitle_ink} px)"
        );
    }
}

#[test]
fn pulse_hover_and_determinism() {
    let r = renderer();
    let base = r.render(BadgeState::Muted, 2.0, 0.0, false).unwrap();
    let again = r.render(BadgeState::Muted, 2.0, 0.0, false).unwrap();
    assert_eq!(
        base.bgra_premultiplied, again.bgra_premultiplied,
        "rendering must be deterministic"
    );

    // pulse = 0 / hover = false must not trigger any glow/ring/brightened stroke.
    let clamped = r.render(BadgeState::Muted, 2.0, -1.0, false).unwrap();
    assert_eq!(base.bgra_premultiplied, clamped.bgra_premultiplied);
    let clamped_hi = r.render(BadgeState::Muted, 2.0, 4.0, false).unwrap();
    let peak = r.render(BadgeState::Muted, 2.0, 1.0, false).unwrap();
    assert_eq!(clamped_hi.bgra_premultiplied, peak.bgra_premultiplied);

    let diff = |a: &overlay_demo::RenderResult, b: &overlay_demo::RenderResult| -> usize {
        a.bgra_premultiplied
            .iter()
            .zip(&b.bgra_premultiplied)
            .filter(|(x, y)| x != y)
            .count()
    };
    assert!(
        diff(&base, &peak) > 500,
        "pulse=1 should visibly change the badge"
    );
    assert!(
        diff(
            &base,
            &r.render(BadgeState::Muted, 2.0, 0.5, false).unwrap()
        ) > 500
    );
    let hovered = r.render(BadgeState::Muted, 2.0, 0.0, true).unwrap();
    assert!(
        diff(&base, &hovered) > 500,
        "hover should visibly lift the badge"
    );
    for state in BadgeState::ALL {
        let a = r.render(state, 1.5, 0.35, true).unwrap();
        let b = r.render(state, 1.5, 0.35, true).unwrap();
        assert_eq!(
            a.bgra_premultiplied, b.bgra_premultiplied,
            "{state:?}: deterministic with animation values"
        );
    }
}

#[test]
fn straight_alpha_png_conversion_roundtrips() {
    let r = renderer();
    let out = r.render(BadgeState::Error, 2.0, 0.4, true).unwrap();
    let rgba = to_rgba_straight(&out);
    assert_eq!(rgba.len(), out.bgra_premultiplied.len());
    let mut checked = 0usize;
    for (src, dst) in out
        .bgra_premultiplied
        .chunks_exact(4)
        .zip(rgba.chunks_exact(4))
    {
        let a = src[3] as u32;
        assert_eq!(dst[3], src[3]);
        if a == 0 {
            assert_eq!(dst, &[0, 0, 0, 0]);
            continue;
        }
        // Re-premultiply the straight RGBA and compare with the source (±1 LSB rounding).
        for (ch, &premul) in [dst[0], dst[1], dst[2]].iter().enumerate() {
            let expected = (premul as u32 * a + 127) / 255;
            let actual = src[[2, 1, 0][ch]] as u32;
            assert!(
                (expected as i32 - actual as i32).abs() <= 1,
                "roundtrip mismatch: png {dst:?} src {src:?}"
            );
        }
        checked += 1;
    }
    assert!(checked > 20_000);
}

#[test]
fn invalid_scales_are_rejected_and_limits_are_honest() {
    let r = renderer();
    for bad in [0.0f32, 0.5, 0.99, 4.01, 100.0, f32::NAN, f32::INFINITY] {
        assert!(
            r.render(BadgeState::Muted, bad, 0.0, false).is_err(),
            "scale {bad} should be rejected"
        );
    }
    assert_eq!(MIN_SCALE, 1.0);
    assert_eq!(MAX_SCALE, 4.0);
    assert!(r.render(BadgeState::Muted, MIN_SCALE, 0.0, false).is_ok());
    assert!(r.render(BadgeState::Muted, MAX_SCALE, 0.0, false).is_ok());
    // pulse values are clamped rather than rejected.
    assert!(r.render(BadgeState::Muted, 1.0, f32::NAN, false).is_ok());
    assert!(r.render(BadgeState::Muted, 1.0, 99.0, false).is_ok());
}

#[test]
fn state_metadata_matches_the_spec() {
    assert_eq!(BadgeState::Muted.title(), "已静音");
    assert_eq!(BadgeState::Muted.subtitle(), "可以放心交谈");
    assert_eq!(BadgeState::Muted.accent(), [0xFF, 0x5D, 0x6C]);
    assert_eq!(BadgeState::Live.title(), "麦克风开启");
    assert_eq!(BadgeState::Live.subtitle(), "正在使用麦克风");
    assert_eq!(BadgeState::Live.accent(), [0x5B, 0xE7, 0xA9]);
    assert_eq!(BadgeState::Error.title(), "麦克风不可用");
    assert_eq!(BadgeState::Error.subtitle(), "请检查输入设备");
    assert_eq!(BadgeState::Error.accent(), [0xFF, 0xB4, 0x54]);
    assert_eq!(BadgeState::ALL.map(|s| s.key()), ["muted", "live", "error"]);
}
