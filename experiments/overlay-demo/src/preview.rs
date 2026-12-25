//! Preview helpers for the demo CLI: straight-alpha conversion, PNG encoding,
//! compositing over generated desktop-ish backgrounds and review sheets.
//!
//! Nothing in this file is needed by the main app — only `render.rs` is.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use crate::render::{
    BadgeRenderer, BadgeState, LevelVisualization, OverlayTheme, RenderResult, COLOR_BG,
    LOGICAL_HEIGHT, LOGICAL_WIDTH,
};

/// One generated file, for the CLI summary.
#[derive(Clone, Debug)]
pub struct PreviewFile {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub note: String,
}

/// Convert premultiplied BGRA to straight-alpha RGBA (for PNG encoding).
///
/// `out = round(channel * 255 / alpha)`; fully transparent pixels become
/// `(0, 0, 0, 0)`. Re-premultiplying the result reproduces the source buffer
/// within ±1 LSB.
pub fn to_rgba_straight(result: &RenderResult) -> Vec<u8> {
    let mut out = vec![0u8; result.bgra_premultiplied.len()];
    for (src, dst) in result
        .bgra_premultiplied
        .chunks_exact(4)
        .zip(out.chunks_exact_mut(4))
    {
        let a = src[3];
        if a == 0 {
            continue;
        }
        let a32 = a as u32;
        dst[0] = ((src[2] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
        dst[1] = ((src[1] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
        dst[2] = ((src[0] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
        dst[3] = a;
    }
    out
}

/// Encode straight-alpha RGBA8 as a true-colour + alpha PNG.
pub fn write_png(path: &Path, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
    if rgba.len() != width as usize * height as usize * 4 {
        return Err(format!(
            "write_png: buffer is {} bytes, expected {} for {width}x{height}",
            rgba.len(),
            width as usize * height as usize * 4
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create_dir_all {}: {e}", parent.display()))?;
    }
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("png header {}: {e}", path.display()))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| format!("png data {}: {e}", path.display()))?;
    writer
        .finish()
        .map_err(|e| format!("png finish {}: {e}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Generated desktop-ish backdrops (so shadow + translucency can be judged)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub enum Scene {
    Dark,
    Light,
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[allow(clippy::too_many_arguments)]
fn add_glow(
    rgb: &mut [f32; 3],
    u: f32,
    v: f32,
    cx: f32,
    cy: f32,
    radius: f32,
    color: [f32; 3],
    strength: f32,
) {
    let dx = (u - cx) / radius;
    let dy = (v - cy) / radius;
    let g = (-(dx * dx + dy * dy) * 2.2).exp();
    for i in 0..3 {
        rgb[i] += color[i] * strength * g;
    }
}

fn scene_rgb(scene: Scene, u: f32, v: f32) -> [f32; 3] {
    match scene {
        Scene::Dark => {
            let mut c = lerp3(
                [12.0, 18.0, 32.0],
                [26.0, 38.0, 58.0],
                (u * 0.45 + v * 0.55).clamp(0.0, 1.0),
            );
            add_glow(&mut c, u, v, 0.14, 0.10, 0.62, [66.0, 104.0, 176.0], 0.42);
            add_glow(&mut c, u, v, 0.88, 0.94, 0.52, [26.0, 142.0, 128.0], 0.27);
            add_glow(&mut c, u, v, 0.62, 0.42, 0.40, [90.0, 70.0, 150.0], 0.13);
            c
        }
        Scene::Light => {
            let mut c = lerp3(
                [246.0, 248.0, 252.0],
                [211.0, 223.0, 238.0],
                (u * 0.45 + v * 0.55).clamp(0.0, 1.0),
            );
            add_glow(&mut c, u, v, 0.15, 0.10, 0.65, [255.0, 255.0, 255.0], 0.72);
            add_glow(&mut c, u, v, 0.90, 0.92, 0.55, [250.0, 226.0, 198.0], 0.42);
            add_glow(&mut c, u, v, 0.72, 0.20, 0.38, [206.0, 224.0, 245.0], 0.25);
            c
        }
    }
}

fn fill_scene(buf: &mut [u8], width: u32, height: u32, scene: Scene) {
    let w = width as usize;
    let h = height as usize;
    for y in 0..h {
        let v = (y as f32 + 0.5) / height as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / width as f32;
            let c = scene_rgb(scene, u, v);
            // Deterministic ±0.5 LSB dither to avoid banding in the gradients.
            let n = (((x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263))
                & 0xff) as f32
                / 255.0
                - 0.5;
            let i = (y * w + x) * 4;
            buf[i] = (c[0] + n).round().clamp(0.0, 255.0) as u8;
            buf[i + 1] = (c[1] + n).round().clamp(0.0, 255.0) as u8;
            buf[i + 2] = (c[2] + n).round().clamp(0.0, 255.0) as u8;
            buf[i + 3] = 255;
        }
    }
}

/// Opaque RGBA canvas (backdrop + composited previews).
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Canvas {
    pub fn with_scene(width: u32, height: u32, scene: Scene) -> Self {
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        fill_scene(&mut rgba, width, height, scene);
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Paint a scene into a sub-rectangle, normalising the gradient to the
    /// cell so each showcase cell is independently lit.
    pub fn paint_scene_cell(&mut self, x0: u32, y0: u32, w: u32, h: u32, scene: Scene) {
        let mut cell = vec![0u8; w as usize * h as usize * 4];
        fill_scene(&mut cell, w, h, scene);
        for y in 0..h {
            for x in 0..w {
                let di = (((y0 + y) * self.width + (x0 + x)) * 4) as usize;
                let si = ((y * w + x) * 4) as usize;
                if di + 4 <= self.rgba.len() && si + 4 <= cell.len() {
                    self.rgba[di..di + 4].copy_from_slice(&cell[si..si + 4]);
                }
            }
        }
    }

    /// Composite a rendered badge (straight-alpha source-over) at `(x, y)`.
    pub fn blend_badge(&mut self, badge: &RenderResult, x: i32, y: i32) {
        let src = to_rgba_straight(badge);
        for sy in 0..badge.height as i32 {
            let dy = y + sy;
            if dy < 0 || dy >= self.height as i32 {
                continue;
            }
            for sx in 0..badge.width as i32 {
                let dx = x + sx;
                if dx < 0 || dx >= self.width as i32 {
                    continue;
                }
                let si = ((sy as u32 * badge.width + sx as u32) * 4) as usize;
                let di = ((dy as u32 * self.width + dx as u32) * 4) as usize;
                let a = src[si + 3] as u32;
                if a == 0 {
                    continue;
                }
                let inv = 255 - a;
                for ch in 0..3 {
                    let mixed =
                        (src[si + ch] as u32 * a + self.rgba[di + ch] as u32 * inv + 127) / 255;
                    self.rgba[di + ch] = mixed.min(255) as u8;
                }
                self.rgba[di + 3] = 255;
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_png(path, &self.rgba, self.width, self.height)
    }
}

// ---------------------------------------------------------------------------
// Preview set
// ---------------------------------------------------------------------------

/// Render the full review set into `out_dir` and return a manifest.
///
/// Layout of the review sheets (all badges are 2× = 440×136 unless noted):
/// * `showcase.png` — 960×540, 3 rows (Muted, Live, Error) × 2 columns:
///   dark desktop backdrop on the left, light desktop backdrop on the right.
/// * `variants.png` — 960×644, two columns per row:
///   row 1: Muted pulse 0.0 / 0.55; row 2: Muted pulse 1.0 / hover;
///   row 3: Live pulse 0.0 / 0.55;  row 4: Error pulse 0.0 / hover.
/// * `scales.png` — 1460×200, Muted at 1.0×, 1.25×, 1.5×, 2.0× on a dark backdrop.
pub fn render_preview_set(
    renderer: &BadgeRenderer,
    out_dir: &Path,
) -> Result<Vec<PreviewFile>, String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("create_dir_all {}: {e}", out_dir.display()))?;
    let mut files = Vec::new();
    let mut push = |path: PathBuf, width: u32, height: u32, note: &str| {
        files.push(PreviewFile {
            path,
            width,
            height,
            note: note.to_string(),
        });
    };

    // --- Required three-state PNGs: straight RGBA, 2× for crisp review. ---
    let mut two_x = Vec::new();
    for state in BadgeState::ALL {
        let result = renderer
            .render(state, 2.0, 0.0, false)
            .map_err(|e| e.to_string())?;
        let rgba = to_rgba_straight(&result);
        let path = out_dir.join(format!("{}.png", state.key()));
        write_png(&path, &rgba, result.width, result.height)?;
        push(
            path,
            result.width,
            result.height,
            "RGBA straight alpha, scale 2.0, pulse 0, hover false",
        );
        two_x.push(result);
    }

    // --- 100 % DPI truth: 220×68 straight RGBA. ---
    for state in BadgeState::ALL {
        let result = renderer
            .render(state, 1.0, 0.0, false)
            .map_err(|e| e.to_string())?;
        let rgba = to_rgba_straight(&result);
        let path = out_dir.join(format!("1x-{}.png", state.key()));
        write_png(&path, &rgba, result.width, result.height)?;
        push(
            path,
            result.width,
            result.height,
            "RGBA straight alpha, scale 1.0 (100% DPI)",
        );
    }

    // --- Composited single-state previews on a light desktop-ish scene. ---
    for (i, state) in BadgeState::ALL.iter().enumerate() {
        let mut canvas = Canvas::with_scene(640, 200, Scene::Light);
        canvas.blend_badge(&two_x[i], 100, 32);
        let path = out_dir.join(format!("composited-{}.png", state.key()));
        canvas.save(&path)?;
        push(
            path,
            640,
            200,
            "light backdrop + 2x badge (shadow & translucency visible)",
        );
    }

    // --- Showcase: dark | light, 3 states. ---
    {
        let w = 960u32;
        let h = 540u32;
        let mut canvas = Canvas::with_scene(w, h, Scene::Dark);
        for row in 0..3u32 {
            let y0 = row * 180;
            canvas.paint_scene_cell(0, y0, 480, 180, Scene::Dark);
            canvas.paint_scene_cell(480, y0, 480, 180, Scene::Light);
        }
        for row in 0..3u32 {
            let y = (row * 180 + 22) as i32;
            canvas.blend_badge(&two_x[row as usize], 20, y);
            canvas.blend_badge(&two_x[row as usize], 500, y);
        }
        let path = out_dir.join("showcase.png");
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "rows: Muted / Live / Error; left dark, right light, 2x",
        );
    }

    // --- Variants: pulse & hover. ---
    {
        let w = 960u32;
        let h = 644u32;
        let mut canvas = Canvas::with_scene(w, h, Scene::Dark);
        let specs: [(BadgeState, f32, bool, i32, i32); 8] = [
            (BadgeState::Muted, 0.0, false, 20, 20),
            (BadgeState::Muted, 0.55, false, 500, 20),
            (BadgeState::Muted, 1.0, false, 20, 176),
            (BadgeState::Muted, 0.0, true, 500, 176),
            (BadgeState::Live, 0.0, false, 20, 332),
            (BadgeState::Live, 0.55, false, 500, 332),
            (BadgeState::Error, 0.0, false, 20, 488),
            (BadgeState::Error, 0.0, true, 500, 488),
        ];
        for (state, pulse, hover, x, y) in specs {
            let result = renderer
                .render(state, 2.0, pulse, hover)
                .map_err(|e| e.to_string())?;
            canvas.blend_badge(&result, x, y);
        }
        let path = out_dir.join("variants.png");
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "pulse 0/0.55/1.0 + hover, 2x; see function docs for layout",
        );
    }

    // --- DPI scale sheet: 1.0 / 1.25 / 1.5 / 2.0. ---
    {
        let w = 1460u32;
        let h = 200u32;
        let mut canvas = Canvas::with_scene(w, h, Scene::Dark);
        let placements: [(f32, i32, i32); 4] = [
            (1.0, 30, 66),
            (1.25, 280, 58),
            (1.5, 590, 49),
            (2.0, 960, 32),
        ];
        for (scale, x, y) in placements {
            let result = renderer
                .render(BadgeState::Muted, scale, 0.0, false)
                .map_err(|e| e.to_string())?;
            canvas.blend_badge(&result, x, y);
        }
        let path = out_dir.join("scales.png");
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "Muted at scale 1.0 (220x68), 1.25 (275x85), 1.5 (330x102), 2.0 (440x136)",
        );
    }

    files.extend(render_theme_preview_set(renderer, out_dir)?);
    Ok(files)
}

/// Theme and live-level review sheets. These are intentionally separate from
/// the original benchmark set so the original `badge-states` previews stay
/// reproducible for the untouched `Midnight` theme.
pub fn render_theme_preview_set(
    renderer: &BadgeRenderer,
    out_dir: &Path,
) -> Result<Vec<PreviewFile>, String> {
    let mut files = Vec::new();
    let mut push = |path: PathBuf, width: u32, height: u32, note: &str| {
        files.push(PreviewFile {
            path,
            width,
            height,
            note: note.to_string(),
        });
    };

    // 3 themes × 3 states, on both dark and light desktops. Columns follow
    // `OverlayTheme::ALL`, rows follow `BadgeState::ALL` (Muted / Live / Error).
    for (scene_name, scene) in [("dark", Scene::Dark), ("light", Scene::Light)] {
        let w = 1440u32;
        let h = 540u32;
        let mut canvas = Canvas::with_scene(w, h, scene);
        for (col, theme) in OverlayTheme::ALL.iter().enumerate() {
            for (row, state) in BadgeState::ALL.iter().enumerate() {
                let result = renderer
                    .render_scene(
                        *state,
                        2.0,
                        0.0,
                        false,
                        *theme,
                        theme.body_radius(),
                        0.0,
                        LevelVisualization::Both,
                    )
                    .map_err(|e| e.to_string())?;
                canvas.blend_badge(&result, (col * 480 + 20) as i32, (row * 180 + 22) as i32);
            }
        }
        let path = out_dir.join(format!("themes-{scene_name}.png"));
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "cols: Midnight / Daylight / Aurora; rows: Muted / Live / Error; 2x",
        );
    }

    // Live loudness sweep (Both mode): rows are themes, columns are 0 / 0.25 /
    // 0.5 / 0.75 / 1.0. Rendered on dark and light backdrops.
    for (scene_name, scene) in [("dark", Scene::Dark), ("light", Scene::Light)] {
        let w = 2400u32;
        let h = 540u32;
        let mut canvas = Canvas::with_scene(w, h, scene);
        for (row, theme) in OverlayTheme::ALL.iter().enumerate() {
            for (col, level) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
                let result = renderer
                    .render_scene(
                        BadgeState::Live,
                        2.0,
                        0.0,
                        false,
                        *theme,
                        theme.body_radius(),
                        *level,
                        LevelVisualization::Both,
                    )
                    .map_err(|e| e.to_string())?;
                canvas.blend_badge(&result, (col * 480 + 20) as i32, (row * 180 + 22) as i32);
            }
        }
        let path = out_dir.join(format!("levels-{scene_name}.png"));
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "cols: level 0 / .25 / .5 / .75 / 1; rows: Midnight / Daylight / Aurora; 2x",
        );
    }

    // Level display modes at a clear speaking level (0.65): Off / Halo / Fill
    // / Both, for both new themes.
    for (scene_name, scene) in [("dark", Scene::Dark), ("light", Scene::Light)] {
        let w = 1920u32;
        let h = 360u32;
        let mut canvas = Canvas::with_scene(w, h, scene);
        let modes = [
            LevelVisualization::Off,
            LevelVisualization::Halo,
            LevelVisualization::Fill,
            LevelVisualization::Both,
        ];
        for (row, theme) in [OverlayTheme::Daylight, OverlayTheme::Aurora]
            .iter()
            .enumerate()
        {
            for (col, mode) in modes.iter().enumerate() {
                let result = renderer
                    .render_scene(
                        BadgeState::Live,
                        2.0,
                        0.0,
                        false,
                        *theme,
                        theme.body_radius(),
                        0.65,
                        *mode,
                    )
                    .map_err(|e| e.to_string())?;
                canvas.blend_badge(&result, (col * 480 + 20) as i32, (row * 180 + 22) as i32);
            }
        }
        let path = out_dir.join(format!("level-modes-{scene_name}.png"));
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "cols: Off / Halo / Fill / Both at level 0.65; rows: Daylight / Aurora; 2x",
        );
    }

    // Corner-radius sweep at a halfway speaking level: rows are themes,
    // columns are radius 0 / 6 / 12 / 22 / 25 DIP. Radius 12 is the default of
    // Daylight/Aurora, radius 22 the default of Midnight; 0 is square and 25 is
    // a full capsule. The level fill is exercised at every setting so any
    // corner overflow outside the outer silhouette would be visible.
    for (scene_name, scene) in [("dark", Scene::Dark), ("light", Scene::Light)] {
        let w = 2400u32;
        let h = 540u32;
        let mut canvas = Canvas::with_scene(w, h, scene);
        for (row, theme) in OverlayTheme::ALL.iter().enumerate() {
            for (col, radius) in [0.0f32, 6.0, 12.0, 22.0, 25.0].iter().enumerate() {
                let result = renderer
                    .render_scene(
                        BadgeState::Live,
                        2.0,
                        0.0,
                        false,
                        *theme,
                        *radius,
                        0.55,
                        LevelVisualization::Both,
                    )
                    .map_err(|e| e.to_string())?;
                canvas.blend_badge(&result, (col * 480 + 20) as i32, (row * 180 + 22) as i32);
            }
        }
        let path = out_dir.join(format!("radii-{scene_name}.png"));
        canvas.save(&path)?;
        push(
            path,
            w,
            h,
            "cols: corner radius 0 / 6 / 12 / 22 / 25 DIP at level .55; rows: Midnight / Daylight / Aurora; 2x",
        );
    }

    Ok(files)
}

/// Utility used by the CLI / tests: expected pixel size for a DPI factor.
pub fn expected_size(scale: f32) -> (u32, u32) {
    (
        (LOGICAL_WIDTH * scale).round() as u32,
        (LOGICAL_HEIGHT * scale).round() as u32,
    )
}

/// Sample the nominal backdrop colour (used in docs/tests only).
pub fn nominal_bg() -> [u8; 3] {
    COLOR_BG
}
