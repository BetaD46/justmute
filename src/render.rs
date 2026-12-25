//! JustMute floating badge — native Win32 renderer core.
//!
//! Self-contained, copy-ready module (`src/render.rs` in the main app). It only
//! depends on the `windows` / `windows-numerics` crates:
//!
//! ```toml
//! windows = { version = "=0.62.2", features = [
//!   "Win32_Foundation", "Win32_Graphics_Direct2D", "Win32_Graphics_Direct2D_Common",
//!   "Win32_Graphics_DirectWrite", "Win32_Graphics_Dxgi_Common",
//!   "Win32_Graphics_Imaging", "Win32_System_Com",
//! ] }
//! windows-numerics = "0.3.1"
//! ```
//!
//! Pipeline: an off-screen WIC 32bpp PBGRA bitmap is wrapped in an
//! `ID2D1RenderTarget` via `ID2D1Factory::CreateWicBitmapRenderTarget`. The
//! pill, glass highlight, icon (path geometry), accent glow and both Chinese
//! text lines (DirectWrite, Microsoft YaHei UI) are drawn by Direct2D at a
//! DPI-scaled coordinate space. The soft drop shadow is then composited
//! analytically onto the same premultiplied BGRA buffer (a smooth rounded-rect
//! SDF gives a cleaner falloff than stacked strokes). `IWICBitmap::Lock`
//! reads the pixels back row-major, top-down.
//!
//! Public API:
//! ```ignore
//! let renderer = BadgeRenderer::new()?;
//! let out = renderer.render(BadgeState::Muted, 2.0, 0.0, false)?;
//! // out.width, out.height, out.bgra_premultiplied (BGRA, premultiplied, top-down)
//! ```
//!
//! Threading: `BadgeRenderer` owns a single-threaded Direct2D factory and COM
//! apartment objects; create it and call [`BadgeRenderer::render`] from the
//! same (UI) thread. Rendering is allocation-light and fast enough to be
//! called on every animation tick before `UpdateLayeredWindow`.

use std::f32::consts::PI;
use std::fmt;
use std::mem::ManuallyDrop;

use serde::{Deserialize, Serialize};
use windows::core::{Error as WinError, Interface, Result as WinResult, BOOL, HRESULT, HSTRING};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1Geometry, ID2D1LinearGradientBrush, ID2D1PathGeometry,
    ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICBitmapLock,
    IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapLockWrite, WICRect,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows_numerics::{Matrix3x2, Vector2};

// ---------------------------------------------------------------------------
// Public constants
// ---------------------------------------------------------------------------

/// Badge canvas size in logical pixels (DIPs) at 96 DPI. This includes the
/// transparent safety margin used by the soft shadow.
pub const LOGICAL_WIDTH: f32 = 220.0;
/// Badge canvas height in logical pixels (DIPs) at 96 DPI.
pub const LOGICAL_HEIGHT: f32 = 68.0;
/// DPI at which one logical pixel equals one physical pixel.
pub const BASE_DPI: f32 = 96.0;
/// Supported DPI factors: 1.0, 1.25, 1.5 and 2.0 are the tested targets.
pub const MIN_SCALE: f32 = 1.0;
/// Upper bound of the supported DPI factor.
pub const MAX_SCALE: f32 = 4.0;
/// Smallest adjustable pill corner radius (DIP). `0` gives a square rectangle.
pub const MIN_CORNER_RADIUS: f32 = 0.0;
/// Largest adjustable pill corner radius (DIP). Equal to half the body height
/// (`BODY.h / 2`), which turns the pill into a full capsule.
pub const MAX_CORNER_RADIUS: f32 = 25.0;

/// Pill background colour (applied at 94 % opacity).
pub const COLOR_BG: [u8; 3] = [0x14, 0x17, 0x1D];
/// Muted accent — coral red.
pub const COLOR_MUTED: [u8; 3] = [0xFF, 0x5D, 0x6C];
/// Live accent — mint green.
pub const COLOR_LIVE: [u8; 3] = [0x5B, 0xE7, 0xA9];
/// Error accent — amber.
pub const COLOR_ERROR: [u8; 3] = [0xFF, 0xB4, 0x54];

/// The pill body in logical canvas coordinates.
const BODY: Rect = Rect {
    x: 8.0,
    y: 7.0,
    w: 204.0,
    h: 50.0,
};
/// Mic glyph centre (before the state specific focus offset).
const ICON_CX: f32 = 42.0;
const ICON_CY: f32 = 31.8;
/// Left edge of the two text lines.
const TEXT_X: f32 = 75.5;
/// Top of the DirectWrite layout box for the title (tuned against YaHei UI).
const TITLE_Y: f32 = 12.4;
/// Top of the DirectWrite layout box for the subtitle.
const SUBTITLE_Y: f32 = 36.0;

const TITLE_FONT_SIZE: f32 = 16.0;
const SUBTITLE_FONT_SIZE: f32 = 11.0;
const TITLE_MAX_WIDTH: f32 = 150.0;
const SUBTITLE_MAX_WIDTH: f32 = 150.0;

/// Soft shadow geometry (logical px): offset downwards, zero at radius 7.5.
const SHADOW_DY: f32 = 2.5;
const SHADOW_RADIUS: f32 = 7.5;
const SHADOW_ALPHA: f32 = 0.40;
const SHADOW_ALPHA_HOVER: f32 = 0.46;

// ---------------------------------------------------------------------------
// Themes and live-level visualisation
// ---------------------------------------------------------------------------

/// Selectable badge appearance. `Midnight` is the original large-radius dark
/// glass design; the two newer themes use a tighter Windows 11-style radius
/// and deliberately brighter palettes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayTheme {
    /// Original look: charcoal glass, 22 DIP corners, mint/coral/amber accents.
    #[default]
    Midnight,
    /// Bright daytime look: translucent icy-white glass, 12 DIP corners, rich
    /// teal/coral/amber accents on dark ink.
    Daylight,
    /// Bright night look: luminous blue glass, 12 DIP corners, vivid aurora
    /// mint/pink/gold accents.
    Aurora,
}

impl OverlayTheme {
    /// All themes in selector order (original first).
    pub const ALL: [OverlayTheme; 3] = [
        OverlayTheme::Midnight,
        OverlayTheme::Daylight,
        OverlayTheme::Aurora,
    ];

    /// Stable lowercase key used in `config.json`.
    pub const fn key(self) -> &'static str {
        match self {
            OverlayTheme::Midnight => "midnight",
            OverlayTheme::Daylight => "daylight",
            OverlayTheme::Aurora => "aurora",
        }
    }

    /// Parse a [`OverlayTheme::key`] (case-insensitive).
    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "midnight" | "original" | "dark" => Some(OverlayTheme::Midnight),
            "daylight" | "light" | "bright" => Some(OverlayTheme::Daylight),
            "aurora" | "vivid" => Some(OverlayTheme::Aurora),
            _ => None,
        }
    }

    /// Short label shown in the settings dropdown.
    pub const fn label(self) -> &'static str {
        match self {
            OverlayTheme::Midnight => "曜夜（原版）",
            OverlayTheme::Daylight => "晴空（清亮浅色）",
            OverlayTheme::Aurora => "极光（清亮深色）",
        }
    }

    /// One-line description used in documentation and tooltips.
    pub const fn blurb(self) -> &'static str {
        match self {
            OverlayTheme::Midnight => "原始深色玻璃，22 px 大圆角",
            OverlayTheme::Daylight => "清亮浅色玻璃，12 px 小圆角",
            OverlayTheme::Aurora => "清亮极光蓝渐变，12 px 小圆角",
        }
    }

    /// Rounded-corner radius of the pill body, in logical pixels.
    pub const fn body_radius(self) -> f32 {
        self.spec().body_radius
    }

    /// Default corner radius for this theme as an integer DIP value for the
    /// settings UI (`22` for the original pill, `12` for the newer themes).
    pub const fn default_corner_radius(self) -> u8 {
        match self {
            OverlayTheme::Midnight => 22,
            OverlayTheme::Daylight | OverlayTheme::Aurora => 12,
        }
    }

    const fn spec(self) -> &'static ThemeSpec {
        match self {
            OverlayTheme::Midnight => &MIDNIGHT_SPEC,
            OverlayTheme::Daylight => &DAYLIGHT_SPEC,
            OverlayTheme::Aurora => &AURORA_SPEC,
        }
    }
}

/// How microphone loudness is drawn on the badge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelVisualization {
    /// No loudness feedback; the badge only shows mute state.
    Off,
    /// A halo/glow around the microphone that grows and brightens with level.
    Halo,
    /// An accent-coloured fill that sweeps across the pill like a progress bar.
    Fill,
    /// Both the halo and the background fill (default).
    #[default]
    Both,
}

impl LevelVisualization {
    /// All visualisation modes in selector order.
    pub const ALL: [LevelVisualization; 4] = [
        LevelVisualization::Off,
        LevelVisualization::Halo,
        LevelVisualization::Fill,
        LevelVisualization::Both,
    ];

    /// Stable lowercase key used in `config.json`.
    pub const fn key(self) -> &'static str {
        match self {
            LevelVisualization::Off => "off",
            LevelVisualization::Halo => "halo",
            LevelVisualization::Fill => "fill",
            LevelVisualization::Both => "both",
        }
    }

    /// Parse a [`LevelVisualization::key`] (case-insensitive).
    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "disabled" => Some(LevelVisualization::Off),
            "halo" | "glow" | "ring" => Some(LevelVisualization::Halo),
            "fill" | "bar" | "meter" => Some(LevelVisualization::Fill),
            "both" | "all" => Some(LevelVisualization::Both),
            _ => None,
        }
    }

    /// Short label shown in the settings dropdown.
    pub const fn label(self) -> &'static str {
        match self {
            LevelVisualization::Off => "关闭",
            LevelVisualization::Halo => "光环",
            LevelVisualization::Fill => "背景填充",
            LevelVisualization::Both => "光环 + 填充",
        }
    }

    /// True when the background fill should be drawn.
    pub const fn shows_fill(self) -> bool {
        matches!(self, LevelVisualization::Fill | LevelVisualization::Both)
    }

    /// True when the icon halo should be drawn.
    pub const fn shows_halo(self) -> bool {
        matches!(self, LevelVisualization::Halo | LevelVisualization::Both)
    }
}

/// Colours and weights that fully describe one badge appearance. Colours are
/// straight sRGB bytes; alpha is specified separately where needed.
struct ThemeSpec {
    body_radius: f32,
    bg_top: [u8; 3],
    bg_bottom: [u8; 3],
    bg_alpha: f32,
    hover_bg_mix: f32,
    hover_bg_alpha: f32,
    highlight_alpha: f32,
    highlight_hover_boost: f32,
    border: [u8; 3],
    border_alpha: f32,
    border_hover_boost: f32,
    border_pulse_boost: f32,
    border_level_boost: f32,
    border_pulse_mix: f32,
    border_level_mix: f32,
    title: [u8; 3],
    title_accent_mix: f32,
    subtitle: [u8; 3],
    subtitle_alpha: f32,
    accent_muted: [u8; 3],
    accent_live: [u8; 3],
    accent_error: [u8; 3],
    cutout: [u8; 3],
    glow_base: f32,
    glow_hover: f32,
    glow_pulse: f32,
    glow_level: f32,
    glow_max: f32,
    halo_alpha: f32,
    fill_alpha: f32,
    icon_fill_base: f32,
    icon_fill_hover: f32,
    icon_fill_level: f32,
    icon_fill_max: f32,
    icon_whiten_level: f32,
    shadow_alpha: f32,
    shadow_hover_alpha: f32,
}

impl ThemeSpec {
    const fn accent(&self, state: BadgeState) -> [u8; 3] {
        match state {
            BadgeState::Muted => self.accent_muted,
            BadgeState::Live => self.accent_live,
            BadgeState::Error => self.accent_error,
        }
    }
}

/// The original appearance, kept bit-for-bit compatible when `level == 0`.
const MIDNIGHT_SPEC: ThemeSpec = ThemeSpec {
    body_radius: 22.0,
    bg_top: COLOR_BG,
    bg_bottom: COLOR_BG,
    bg_alpha: 0.94,
    hover_bg_mix: 0.045,
    hover_bg_alpha: 0.95,
    highlight_alpha: 0.062,
    highlight_hover_boost: 0.020,
    border: [255, 255, 255],
    border_alpha: 0.12,
    border_hover_boost: 0.08,
    border_pulse_boost: 0.18,
    border_level_boost: 0.10,
    border_pulse_mix: 0.30,
    border_level_mix: 0.20,
    title: [249, 250, 252],
    title_accent_mix: 0.09,
    subtitle: [255, 255, 255],
    subtitle_alpha: 0.56,
    accent_muted: COLOR_MUTED,
    accent_live: COLOR_LIVE,
    accent_error: COLOR_ERROR,
    cutout: COLOR_BG,
    glow_base: 0.10,
    glow_hover: 0.05,
    glow_pulse: 0.30,
    glow_level: 0.38,
    glow_max: 0.74,
    halo_alpha: 0.72,
    fill_alpha: 0.20,
    icon_fill_base: 0.16,
    icon_fill_hover: 0.04,
    icon_fill_level: 0.12,
    icon_fill_max: 0.46,
    icon_whiten_level: 0.24,
    shadow_alpha: SHADOW_ALPHA,
    shadow_hover_alpha: SHADOW_ALPHA_HOVER,
};

/// Icy-white glass with saturated, high-contrast accents and a restrained
/// 12 DIP corner radius. The top glow is bright enough to read on both light
/// and dark desktops; a cool outline keeps the pill defined on pale wallpapers.
const DAYLIGHT_SPEC: ThemeSpec = ThemeSpec {
    body_radius: 12.0,
    bg_top: [251, 253, 255],
    bg_bottom: [228, 241, 255],
    bg_alpha: 0.96,
    hover_bg_mix: 0.025,
    hover_bg_alpha: 0.97,
    highlight_alpha: 0.55,
    highlight_hover_boost: 0.06,
    border: [164, 198, 228],
    border_alpha: 0.60,
    border_hover_boost: 0.16,
    border_pulse_boost: 0.12,
    border_level_boost: 0.10,
    border_pulse_mix: 0.55,
    border_level_mix: 0.38,
    title: [15, 35, 55],
    title_accent_mix: 0.06,
    subtitle: [74, 95, 118],
    subtitle_alpha: 0.94,
    accent_muted: [0xF0, 0x4B, 0x5A],
    accent_live: [0x08, 0xA6, 0x8C],
    accent_error: [0xDD, 0x83, 0x0D],
    cutout: [0xEF, 0xF6, 0xFE],
    glow_base: 0.08,
    glow_hover: 0.04,
    glow_pulse: 0.24,
    glow_level: 0.38,
    glow_max: 0.62,
    halo_alpha: 0.82,
    fill_alpha: 0.20,
    icon_fill_base: 0.15,
    icon_fill_hover: 0.04,
    icon_fill_level: 0.12,
    icon_fill_max: 0.44,
    icon_whiten_level: 0.0,
    shadow_alpha: 0.30,
    shadow_hover_alpha: 0.36,
};

/// Luminous blue glass that lifts the original dark silhouette without the
/// charcoal-and-mint look: a clear sky-to-deep-blue gradient, tighter corners
/// and bright aurora accents.
const AURORA_SPEC: ThemeSpec = ThemeSpec {
    body_radius: 12.0,
    bg_top: [22, 83, 122],
    bg_bottom: [11, 37, 63],
    bg_alpha: 0.94,
    hover_bg_mix: 0.05,
    hover_bg_alpha: 0.95,
    highlight_alpha: 0.11,
    highlight_hover_boost: 0.03,
    border: [168, 227, 255],
    border_alpha: 0.18,
    border_hover_boost: 0.08,
    border_pulse_boost: 0.18,
    border_level_boost: 0.12,
    border_pulse_mix: 0.42,
    border_level_mix: 0.36,
    title: [244, 251, 255],
    title_accent_mix: 0.08,
    subtitle: [210, 232, 248],
    subtitle_alpha: 0.74,
    accent_muted: [0xFF, 0x6F, 0x8E],
    accent_live: [0x57, 0xF2, 0xC4],
    accent_error: [0xFF, 0xD1, 0x66],
    cutout: [12, 40, 66],
    glow_base: 0.12,
    glow_hover: 0.05,
    glow_pulse: 0.28,
    glow_level: 0.42,
    glow_max: 0.74,
    halo_alpha: 0.84,
    fill_alpha: 0.24,
    icon_fill_base: 0.17,
    icon_fill_hover: 0.04,
    icon_fill_level: 0.14,
    icon_fill_max: 0.48,
    icon_whiten_level: 0.18,
    shadow_alpha: 0.42,
    shadow_hover_alpha: 0.48,
};

// ---------------------------------------------------------------------------
// Small value types
// ---------------------------------------------------------------------------

/// Badge state. Text, accent colour and icon cues derive from this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BadgeState {
    /// Microphone muted — coral red, mic with a slash.
    Muted,
    /// Microphone live — mint green, mic with two sound waves.
    Live,
    /// Microphone unavailable — amber, mic with a small alert badge.
    Error,
}

impl BadgeState {
    /// All states in preview order.
    pub const ALL: [BadgeState; 3] = [BadgeState::Muted, BadgeState::Live, BadgeState::Error];

    /// Stable lowercase identifier (`muted`, `live`, `error`).
    pub const fn key(self) -> &'static str {
        match self {
            BadgeState::Muted => "muted",
            BadgeState::Live => "live",
            BadgeState::Error => "error",
        }
    }

    /// Parse a [`BadgeState::key`] (case-insensitive).
    pub fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "muted" | "mute" | "off" => Some(BadgeState::Muted),
            "live" | "on" | "active" => Some(BadgeState::Live),
            "error" | "unavailable" => Some(BadgeState::Error),
            _ => None,
        }
    }

    /// Chinese title line.
    pub const fn title(self) -> &'static str {
        match self {
            BadgeState::Muted => "已静音",
            BadgeState::Live => "麦克风开启",
            BadgeState::Error => "麦克风不可用",
        }
    }

    /// Chinese subtitle line.
    pub const fn subtitle(self) -> &'static str {
        match self {
            // The subtitle stays meaningful in both interactive and
            // click-through modes; click/drag hints live in the tray menu,
            // settings and README instead.
            BadgeState::Muted => "可以放心交谈",
            BadgeState::Live => "正在使用麦克风",
            BadgeState::Error => "请检查输入设备",
        }
    }

    /// Accent colour for the icon, glow and pulse ring.
    pub const fn accent(self) -> [u8; 3] {
        match self {
            BadgeState::Muted => COLOR_MUTED,
            BadgeState::Live => COLOR_LIVE,
            BadgeState::Error => COLOR_ERROR,
        }
    }

    const fn index(self) -> usize {
        match self {
            BadgeState::Muted => 0,
            BadgeState::Live => 1,
            BadgeState::Error => 2,
        }
    }

    /// Centre of the whole icon group (including waves / alert badge). Used
    /// for the ambient accent glow and the pulse ring.
    const fn focus(self) -> (f32, f32) {
        match self {
            BadgeState::Muted => (42.0, 32.0),
            BadgeState::Live => (46.5, 32.0),
            BadgeState::Error => (45.0, 32.0),
        }
    }
}

/// Raw render output: straight dimensions plus premultiplied BGRA pixels.
///
/// `bgra_premultiplied` is row-major, top-down, 4 bytes per pixel
/// (`B, G, R, A`), exactly what `UpdateLayeredWindow` expects in a 32bpp
/// top-down DIB section (`BI_RGB`, negative height) after copying rows or
/// directly with a top-down DIB.
#[derive(Clone, Debug)]
pub struct RenderResult {
    /// Pixel width (`round(220 * scale)`).
    pub width: u32,
    /// Pixel height (`round(68 * scale)`).
    pub height: u32,
    /// Raw premultiplied BGRA pixels, `width * height * 4` bytes.
    pub bgra_premultiplied: Vec<u8>,
    /// State that produced this bitmap.
    pub state: BadgeState,
    /// DPI factor used.
    pub scale: f32,
    /// Clamped pulse value used.
    pub pulse: f32,
    /// Whether the hover styling was used.
    pub hover: bool,
    /// Theme used for this frame.
    pub theme: OverlayTheme,
    /// Effective (clamped, gamma-mapped) audio level used for this frame.
    /// Zero when the visualisation is off or no level was supplied.
    pub level: f32,
    /// Visualisation mode used for this frame.
    pub level_style: LevelVisualization,
    /// Effective pill corner radius in DIPs (clamped to `MIN_CORNER_RADIUS..=MAX_CORNER_RADIUS`).
    pub corner_radius: f32,
}

impl RenderResult {
    /// Read one premultiplied `[B, G, R, A]` pixel (top-left origin).
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = ((y * self.width + x) * 4) as usize;
        Some([
            self.bgra_premultiplied[i],
            self.bgra_premultiplied[i + 1],
            self.bgra_premultiplied[i + 2],
            self.bgra_premultiplied[i + 3],
        ])
    }
}

/// Error returned by [`BadgeRenderer`].
#[derive(Debug, Clone)]
pub struct RenderError {
    stage: &'static str,
    detail: String,
    hresult: Option<i32>,
}

impl RenderError {
    fn win(stage: &'static str, err: WinError) -> Self {
        Self {
            stage,
            detail: err.message(),
            hresult: Some(err.code().0),
        }
    }

    fn hr(stage: &'static str, hr: HRESULT) -> Self {
        Self::win(stage, WinError::from_hresult(hr))
    }

    fn msg(stage: &'static str, detail: impl Into<String>) -> Self {
        Self {
            stage,
            detail: detail.into(),
            hresult: None,
        }
    }

    /// Pipeline stage that failed (for logs).
    pub fn stage(&self) -> &'static str {
        self.stage
    }

    /// HRESULT, when the failure came from Win32.
    pub fn hresult(&self) -> Option<i32> {
        self.hresult
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.hresult {
            Some(code) => write!(
                f,
                "{}: {} (HRESULT 0x{:08X})",
                self.stage, self.detail, code as u32
            ),
            None => write!(f, "{}: {}", self.stage, self.detail),
        }
    }
}

impl std::error::Error for RenderError {}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

#[derive(Clone)]
struct TextLayouts {
    title: IDWriteTextLayout,
    subtitle: IDWriteTextLayout,
}

/// Pays back a successful `CoInitializeEx` when the renderer is dropped. It
/// is the last field of [`BadgeRenderer`], so COM objects are released first.
struct ComGuard {
    owned: bool,
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owned {
            unsafe { CoUninitialize() };
        }
    }
}

/// Stateful, reusable badge renderer.
///
/// Create once (on the UI thread) and call [`BadgeRenderer::render`] whenever
/// the state, hover flag or pulse animation changes.
pub struct BadgeRenderer {
    d2d: ID2D1Factory,
    // Kept alive for the lifetime of the text layouts (not read directly after setup).
    _dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    round_stroke: ID2D1StrokeStyle,
    cradle: ID2D1PathGeometry,
    wave_inner: ID2D1PathGeometry,
    wave_outer: ID2D1PathGeometry,
    layouts: [TextLayouts; 3],
    family_name: String,
    // Must be dropped last.
    _com: ComGuard,
}

impl BadgeRenderer {
    /// Create the Direct2D / DirectWrite / WIC resources.
    ///
    /// COM is initialised as an STA if the calling thread has not initialised
    /// it yet; an existing MTA/STA on the thread is accepted. A successful
    /// initialisation is balanced by `CoUninitialize` in `Drop`.
    pub fn new() -> Result<Self, RenderError> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let owned = if hr.is_ok() {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                // Thread already has a different COM apartment: just use it.
                false
            } else {
                return Err(RenderError::hr("CoInitializeEx", hr));
            };
            match Self::create(owned) {
                Ok(renderer) => Ok(renderer),
                Err(err) => {
                    if owned {
                        CoUninitialize();
                    }
                    Err(err)
                }
            }
        }
    }

    fn create(com_owned: bool) -> Result<Self, RenderError> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                .map_err(|e| RenderError::win("D2D1CreateFactory", e))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| RenderError::win("DWriteCreateFactory", e))?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| RenderError::win("CoCreateInstance(WIC)", e))?;

            let (family, family_name) = resolve_font_family(&dwrite);
            let locale = HSTRING::from("zh-CN");

            let title_format = dwrite
                .CreateTextFormat(
                    &family,
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    TITLE_FONT_SIZE,
                    &locale,
                )
                .map_err(|e| RenderError::win("CreateTextFormat(title)", e))?;
            configure_text_format(&title_format, 22.0, 17.0)
                .map_err(|e| RenderError::win("ConfigureTextFormat(title)", e))?;

            let subtitle_format = dwrite
                .CreateTextFormat(
                    &family,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    SUBTITLE_FONT_SIZE,
                    &locale,
                )
                .map_err(|e| RenderError::win("CreateTextFormat(subtitle)", e))?;
            configure_text_format(&subtitle_format, 16.0, 12.0)
                .map_err(|e| RenderError::win("ConfigureTextFormat(subtitle)", e))?;

            let round_stroke = d2d
                .CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                    },
                    None,
                )
                .map_err(|e| RenderError::win("CreateStrokeStyle", e))?;

            let cradle = build_cradle(&d2d)
                .map_err(|e| RenderError::win("CreatePathGeometry(cradle)", e))?;
            let wave_inner = build_wave(&d2d, 14.2)
                .map_err(|e| RenderError::win("CreatePathGeometry(wave)", e))?;
            let wave_outer = build_wave(&d2d, 18.2)
                .map_err(|e| RenderError::win("CreatePathGeometry(wave)", e))?;

            let layouts = [
                build_layouts(&dwrite, &title_format, &subtitle_format, BadgeState::Muted)?,
                build_layouts(&dwrite, &title_format, &subtitle_format, BadgeState::Live)?,
                build_layouts(&dwrite, &title_format, &subtitle_format, BadgeState::Error)?,
            ];

            Ok(Self {
                d2d,
                _dwrite: dwrite,
                wic,
                round_stroke,
                cradle,
                wave_inner,
                wave_outer,
                layouts,
                family_name,
                _com: ComGuard { owned: com_owned },
            })
        }
    }

    /// The Chinese font family actually resolved from DirectWrite's system
    /// font collection (`Microsoft YaHei UI`, falling back to `Microsoft YaHei`).
    pub fn font_family(&self) -> &str {
        &self.family_name
    }

    /// Render one badge frame with the original appearance, the original
    /// 22 DIP corner radius, and no live-level feedback. Equivalent to calling
    /// [`BadgeRenderer::render_scene`] with `OverlayTheme::Midnight`,
    /// `corner_radius = 22.0`, and `level = 0.0`.
    ///
    /// * `state` — which of the three states to draw.
    /// * `scale` — DPI factor in `[1.0, 4.0]`; tested at 1.0 / 1.25 / 1.5 / 2.0.
    ///   At 96 DPI `scale = 1.0` gives a 220×68 px bitmap.
    /// * `pulse` — 0.0 = rest, 1.0 = peak transition highlight. Values are
    ///   clamped to `0..=1`. For a one-shot ping animate e.g.
    ///   `pulse = sin(π * t)`, t ∈ [0, 1]; for a breathing halo oscillate 0↔1.
    ///   The effect is an expanding ring around the icon, a stronger accent
    ///   glow and an accent-tinted brighter border. `pulse = 0` adds nothing.
    /// * `hover` — subtle lift: lighter fill, brighter border and shadow,
    ///   slightly stronger icon glow.
    ///
    /// The returned buffer is premultiplied BGRA, top-down, unpadded.
    pub fn render(
        &self,
        state: BadgeState,
        scale: f32,
        pulse: f32,
        hover: bool,
    ) -> Result<RenderResult, RenderError> {
        self.render_scene(
            state,
            scale,
            pulse,
            hover,
            OverlayTheme::Midnight,
            OverlayTheme::Midnight.body_radius(),
            0.0,
            LevelVisualization::Both,
        )
    }

    /// Render one badge frame with a selectable theme and live input level.
    ///
    /// * `theme` — original `Midnight`, bright `Daylight`, or vivid `Aurora`.
    /// * `corner_radius` — adjustable pill corner radius in DIPs, clamped to
    ///   `MIN_CORNER_RADIUS..=MAX_CORNER_RADIUS` (0 = square, 25 = full pill).
    ///   Non-finite values fall back to the theme's default radius. The
    ///   loudness fill is clipped to this rounded body, so its corners stay
    ///   inside the outer curve at every radius and fill percentage.
    /// * `level` — smoothed microphone loudness in `0..=1`; non-finite values
    ///   and out-of-range values are clamped to silence / full scale.
    /// * `level_style` — draws the halo, the background fill, both, or neither.
    ///   When `Off`, the frame is identical to `level = 0.0`.
    ///
    /// The returned buffer is premultiplied BGRA, top-down, unpadded.
    pub fn render_scene(
        &self,
        state: BadgeState,
        scale: f32,
        pulse: f32,
        hover: bool,
        theme: OverlayTheme,
        corner_radius: f32,
        level: f32,
        level_style: LevelVisualization,
    ) -> Result<RenderResult, RenderError> {
        if !scale.is_finite() || scale < MIN_SCALE || scale > MAX_SCALE {
            return Err(RenderError::msg(
                "scale",
                format!("scale must be finite and within {MIN_SCALE}..={MAX_SCALE}, got {scale}"),
            ));
        }
        let pulse = if pulse.is_finite() {
            pulse.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let corner_radius = if corner_radius.is_finite() {
            corner_radius.clamp(MIN_CORNER_RADIUS, MAX_CORNER_RADIUS)
        } else {
            theme.body_radius()
        };
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let level = if level_style == LevelVisualization::Off {
            0.0
        } else {
            level
        };

        let width = (LOGICAL_WIDTH * scale).round() as u32;
        let height = (LOGICAL_HEIGHT * scale).round() as u32;

        let bitmap: IWICBitmap = unsafe {
            self.wic
                .CreateBitmap(
                    width,
                    height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )
                .map_err(|e| RenderError::win("IWICImagingFactory::CreateBitmap", e))?
        };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: BASE_DPI * scale,
            dpiY: BASE_DPI * scale,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt: ID2D1RenderTarget = unsafe {
            self.d2d
                .CreateWicBitmapRenderTarget(&bitmap, &props)
                .map_err(|e| RenderError::win("CreateWicBitmapRenderTarget", e))?
        };

        let draw_result = self.draw(
            &rt,
            state,
            pulse,
            hover,
            theme,
            corner_radius,
            level,
            level_style,
        );
        // Always close the Direct2D batch, even when a draw call failed.
        let end_result = unsafe { rt.EndDraw(None, None) };
        draw_result.map_err(|e| RenderError::win("Draw", e))?;
        end_result.map_err(|e| RenderError::win("EndDraw", e))?;

        let mut pixels = read_back(&bitmap, width, height)?;
        drop(rt);
        drop(bitmap);

        let spec = theme.spec();
        let shadow_alpha = if hover {
            spec.shadow_hover_alpha
        } else {
            spec.shadow_alpha
        };
        composite_shadow(&mut pixels, width, height, shadow_alpha, corner_radius);

        Ok(RenderResult {
            width,
            height,
            bgra_premultiplied: pixels,
            state,
            scale,
            pulse,
            hover,
            theme,
            level,
            level_style,
            corner_radius,
        })
    }

    fn draw(
        &self,
        rt: &ID2D1RenderTarget,
        state: BadgeState,
        pulse: f32,
        hover: bool,
        theme: OverlayTheme,
        corner_radius: f32,
        level: f32,
        level_style: LevelVisualization,
    ) -> WinResult<()> {
        unsafe {
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F::default()));

            let spec = theme.spec();
            let accent = spec.accent(state);
            let bg_top = if hover {
                mix_rgb(spec.bg_top, [255, 255, 255], spec.hover_bg_mix)
            } else {
                spec.bg_top
            };
            let bg_bottom = if hover {
                mix_rgb(spec.bg_bottom, [255, 255, 255], spec.hover_bg_mix)
            } else {
                spec.bg_bottom
            };
            let bg_alpha = if hover {
                spec.hover_bg_alpha
            } else {
                spec.bg_alpha
            };
            let title_rgb = mix_rgb(spec.title, accent, spec.title_accent_mix);
            let (focus_x, focus_y) = state.focus();

            let body_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: BODY.x,
                    top: BODY.y,
                    right: BODY.x + BODY.w,
                    bottom: BODY.y + BODY.h,
                },
                radiusX: corner_radius,
                radiusY: corner_radius,
            };

            // 1) Pill fill. Flat themes (the original) use a solid brush; the
            //    newer themes use a smooth vertical glass gradient.
            if bg_top == bg_bottom {
                let fill_brush = solid(rt, color(bg_top, bg_alpha))?;
                rt.FillRoundedRectangle(&body_rr, &fill_brush);
            } else {
                let fill_brush = linear_gradient_brush(
                    rt,
                    (BODY.x + BODY.w * 0.5, BODY.y),
                    (BODY.x + BODY.w * 0.5, BODY.y + BODY.h),
                    &[
                        (0.0, color(bg_top, bg_alpha)),
                        (1.0, color(bg_bottom, bg_alpha)),
                    ],
                )?;
                rt.FillRoundedRectangle(&body_rr, &fill_brush);
            }

            // 1b) Loudness fill: an accent-tinted inset pill that grows from
            //     the left edge with the smoothed microphone level, like a
            //     progress bar. Its radius follows the *effective* (possibly
            //     user-adjusted) outer radius. At narrow fill widths the right
            //     cap's radius has to be limited by half the width, so the
            //     left corners can become rounder than the outer curve and
            //     would poke out. A geometric layer clip to the full pill body
            //     guarantees the fill can never escape the outer silhouette,
            //     while keeping the inset-2 rounded left edge and rounded
            //     right cap at every radius.
            if level_style.shows_fill() && level > 0.004 {
                let inner_w = BODY.w - 4.0;
                let fill_w = inner_w * level;
                if fill_w >= 2.0 {
                    let fill_x = BODY.x + 2.0;
                    let fill_y = BODY.y + 2.0;
                    let fill_h = BODY.h - 4.0;
                    let fill_r = (corner_radius - 2.0)
                        .max(0.0)
                        .min(fill_w * 0.5)
                        .min(fill_h * 0.5);
                    let start_alpha = spec.fill_alpha * (0.65 + 0.25 * level);
                    let end_alpha = spec.fill_alpha * (1.0 + 0.25 * level);
                    let fill_brush = linear_gradient_brush(
                        rt,
                        (fill_x, fill_y),
                        (fill_x + fill_w, fill_y),
                        &[
                            (0.0, color(accent, start_alpha)),
                            (1.0, color(accent, end_alpha)),
                        ],
                    )?;
                    let fill_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: fill_x,
                            top: fill_y,
                            right: fill_x + fill_w,
                            bottom: fill_y + fill_h,
                        },
                        radiusX: fill_r,
                        radiusY: fill_r,
                    };
                    fill_clipped_to_pill(rt, &self.d2d, &body_rr, &fill_rr, &fill_brush)?;
                }
            }

            // 2) Glass highlight: white fading from the top edge.
            let highlight = linear_fade_brush(
                rt,
                (BODY.x + BODY.w * 0.5, BODY.y),
                (BODY.x + BODY.w * 0.5, BODY.y + BODY.h * 0.72),
                spec.highlight_alpha
                    + if hover {
                        spec.highlight_hover_boost
                    } else {
                        0.0
                    },
            )?;
            rt.FillRoundedRectangle(&body_rr, &highlight);

            // 3) Ambient accent glow behind the icon cluster (stays inside
            //    the pill: radius 25 centred at y = 32 touches top/bottom
            //    only where its alpha has already faded to zero).
            let glow_strength = (spec.glow_base
                + if hover { spec.glow_hover } else { 0.0 }
                + spec.glow_pulse * pulse
                + spec.glow_level * level)
                .min(spec.glow_max);
            let glow_brush = radial_glow_brush(rt, focus_x, focus_y, 25.0, accent, glow_strength)?;
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(focus_x, focus_y),
                    radiusX: 25.0,
                    radiusY: 25.0,
                },
                &glow_brush,
            );

            // 4) Pulse ring: expands and dims as pulse goes 0 -> 1.
            if pulse > 0.001 {
                let ring_radius = 18.0 + 4.5 * pulse;
                let ring_alpha = 0.58 * pulse * (1.0 - 0.30 * pulse);
                let ring_brush = solid(rt, color(accent, ring_alpha))?;
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(focus_x, focus_y),
                        radiusX: ring_radius,
                        radiusY: ring_radius,
                    },
                    &ring_brush,
                    1.5,
                    &self.round_stroke,
                );
            }

            // 4b) Loudness halo: a ring around the icon cluster whose radius,
            //     stroke width and opacity all grow with the input level. At
            //     full level it still sits inside the pill and outside the
            //     microphone/wave glyphs.
            if level_style.shows_halo() && level > 0.004 {
                let halo_radius = 20.2 + 3.8 * level;
                let halo_alpha = spec.halo_alpha * level.powf(0.75);
                let halo_width = 1.2 + 1.2 * level;
                let halo_brush = solid(rt, color(accent, halo_alpha))?;
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(focus_x, focus_y),
                        radiusX: halo_radius,
                        radiusY: halo_radius,
                    },
                    &halo_brush,
                    halo_width,
                    &self.round_stroke,
                );
            }

            // 5) Icon cluster.
            let icon_color = mix_rgb(accent, [255, 255, 255], spec.icon_whiten_level * level);
            let accent_brush = solid(rt, color(icon_color, 1.0))?;
            let fill_alpha = (spec.icon_fill_base
                + if hover { spec.icon_fill_hover } else { 0.0 }
                + spec.icon_fill_level * level
                + 0.10 * pulse)
                .min(spec.icon_fill_max);
            let capsule_fill = solid(rt, color(accent, fill_alpha))?;
            // A muted slash or alert medallion cuts the glyph with a stroke
            // coloured like the local glass. Approximate the level tint under
            // the left-side icon so the cutout still blends when the bar is
            // filled to the microphone.
            let icon_fill_tint = if level_style.shows_fill() {
                spec.fill_alpha * (0.65 + 0.25 * level) * level
            } else {
                0.0
            };
            let cutout_rgb = mix_rgb(spec.cutout, accent, icon_fill_tint.clamp(0.0, 0.9));
            let cutout = solid(rt, color(cutout_rgb, 1.0))?;
            let wave_brush = solid(rt, color(icon_color, 0.96))?;

            // Capsule: subtle semi-filled body + 2.0 px outline.
            let capsule = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: ICON_CX - 5.8,
                    top: ICON_CY - 15.0,
                    right: ICON_CX + 5.8,
                    bottom: ICON_CY + 2.2,
                },
                radiusX: 5.8,
                radiusY: 5.8,
            };
            rt.FillRoundedRectangle(&capsule, &capsule_fill);
            rt.DrawRoundedRectangle(&capsule, &accent_brush, 2.0, &self.round_stroke);
            // Cradle ("U" arc), stem and base.
            rt.DrawGeometry(&self.cradle, &accent_brush, 2.0, &self.round_stroke);
            rt.DrawLine(
                Vector2::new(ICON_CX, ICON_CY + 8.7),
                Vector2::new(ICON_CX, ICON_CY + 14.4),
                &accent_brush,
                2.0,
                &self.round_stroke,
            );
            rt.DrawLine(
                Vector2::new(ICON_CX - 5.8, ICON_CY + 14.4),
                Vector2::new(ICON_CX + 5.8, ICON_CY + 14.4),
                &accent_brush,
                2.0,
                &self.round_stroke,
            );

            match state {
                BadgeState::Muted => {
                    // A diagonal slash with a body-coloured "cut" stroke so
                    // it reads as a clean gap through the glyph.
                    let p0 = Vector2::new(ICON_CX - 10.8, ICON_CY + 14.6);
                    let p1 = Vector2::new(ICON_CX + 10.8, ICON_CY - 14.9);
                    rt.DrawLine(p0, p1, &cutout, 5.6, &self.round_stroke);
                    rt.DrawLine(p0, p1, &accent_brush, 2.4, &self.round_stroke);
                }
                BadgeState::Live => {
                    // Two sound-wave arcs to the right of the microphone.
                    rt.DrawGeometry(&self.wave_inner, &wave_brush, 1.8, &self.round_stroke);
                    rt.DrawGeometry(&self.wave_outer, &wave_brush, 1.8, &self.round_stroke);
                }
                BadgeState::Error => {
                    // Small amber alert medallion with a dark "!".
                    let cx = 53.0;
                    let cy = 43.5;
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(cx, cy),
                            radiusX: 7.8,
                            radiusY: 7.8,
                        },
                        &cutout,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(cx, cy),
                            radiusX: 6.2,
                            radiusY: 6.2,
                        },
                        &accent_brush,
                    );
                    rt.DrawLine(
                        Vector2::new(cx, cy - 2.9),
                        Vector2::new(cx, cy + 0.5),
                        &cutout,
                        1.9,
                        &self.round_stroke,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(cx, cy + 3.1),
                            radiusX: 1.12,
                            radiusY: 1.12,
                        },
                        &cutout,
                    );
                }
            }

            // 6) Text (DirectWrite layouts; grayscale AA is mandatory on an
            //    alpha render target — ClearType would produce colour fringes
            //    and wrong alpha).
            let layouts = &self.layouts[state.index()];
            let title_brush = solid(rt, color(title_rgb, 1.0))?;
            let subtitle_brush = solid(rt, color(spec.subtitle, spec.subtitle_alpha))?;
            rt.DrawTextLayout(
                Vector2::new(TEXT_X, TITLE_Y),
                &layouts.title,
                &title_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            rt.DrawTextLayout(
                Vector2::new(TEXT_X, SUBTITLE_Y),
                &layouts.subtitle,
                &subtitle_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );

            // 7) 1 DIP border, inset by 0.5 DIP so it sits on the inner edge
            //    of the pill. At 96 DPI this is a crisp 1 px line. Pulse and
            //    loudness both tint it toward the current accent.
            let border_mix =
                (spec.border_pulse_mix * pulse + spec.border_level_mix * level).min(1.0);
            let border_rgb = mix_rgb(spec.border, accent, border_mix);
            let border_alpha = spec.border_alpha
                + if hover { spec.border_hover_boost } else { 0.0 }
                + spec.border_pulse_boost * pulse
                + spec.border_level_boost * level;
            let border_brush = solid(rt, color(border_rgb, border_alpha.min(0.90)))?;
            let border_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: BODY.x + 0.5,
                    top: BODY.y + 0.5,
                    right: BODY.x + BODY.w - 0.5,
                    bottom: BODY.y + BODY.h - 0.5,
                },
                radiusX: (corner_radius - 0.5).max(0.0),
                radiusY: (corner_radius - 0.5).max(0.0),
            };
            rt.DrawRoundedRectangle(&border_rr, &border_brush, 1.0, None::<&ID2D1StrokeStyle>);

            // Some builds of DirectWrite are sensitive to dynamic collections;
            // the ring/glow brushes above are intentionally short-lived.
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Text / font setup
// ---------------------------------------------------------------------------

const FONT_CANDIDATES: [&str; 3] = ["Microsoft YaHei UI", "Microsoft YaHei", "Segoe UI"];

fn resolve_font_family(dwrite: &IDWriteFactory) -> (HSTRING, String) {
    unsafe {
        let mut collection: Option<IDWriteFontCollection> = None;
        if dwrite
            .GetSystemFontCollection(&mut collection, false)
            .is_ok()
        {
            if let Some(collection) = collection {
                for candidate in FONT_CANDIDATES {
                    let family = HSTRING::from(candidate);
                    let mut index = 0u32;
                    let mut exists = BOOL(0);
                    if collection
                        .FindFamilyName(&family, &mut index, &mut exists)
                        .is_ok()
                        && exists.as_bool()
                    {
                        return (family, candidate.to_string());
                    }
                }
            }
        }
    }
    (
        HSTRING::from(FONT_CANDIDATES[0]),
        FONT_CANDIDATES[0].to_string(),
    )
}

fn configure_text_format(
    format: &IDWriteTextFormat,
    line_height: f32,
    baseline: f32,
) -> WinResult<()> {
    unsafe {
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        // Uniform line height + baseline keeps the CJK ink vertically stable
        // across systems: title ink top ≈ layout top + 3, subtitle ≈ +2.
        format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line_height, baseline)?;
    }
    Ok(())
}

fn build_layouts(
    dwrite: &IDWriteFactory,
    title_format: &IDWriteTextFormat,
    subtitle_format: &IDWriteTextFormat,
    state: BadgeState,
) -> Result<TextLayouts, RenderError> {
    let title_chars: Vec<u16> = state.title().encode_utf16().collect();
    let subtitle_chars: Vec<u16> = state.subtitle().encode_utf16().collect();
    unsafe {
        let title = dwrite
            .CreateTextLayout(&title_chars, title_format, TITLE_MAX_WIDTH, 30.0)
            .map_err(|e| RenderError::win("CreateTextLayout(title)", e))?;
        let subtitle = dwrite
            .CreateTextLayout(&subtitle_chars, subtitle_format, SUBTITLE_MAX_WIDTH, 22.0)
            .map_err(|e| RenderError::win("CreateTextLayout(subtitle)", e))?;
        Ok(TextLayouts { title, subtitle })
    }
}

// ---------------------------------------------------------------------------
// Geometry (factory-level, built once)
// ---------------------------------------------------------------------------

/// U-shaped cradle: three-o'clock and nine-o'clock points joined through the
/// bottom with two cubic Béziers (κ = 0.5523 for a half circle of radius 10).
fn build_cradle(factory: &ID2D1Factory) -> WinResult<ID2D1PathGeometry> {
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let left = Vector2::new(ICON_CX - 10.0, ICON_CY - 1.3);
        let bottom = Vector2::new(ICON_CX, ICON_CY + 8.7);
        let right = Vector2::new(ICON_CX + 10.0, ICON_CY - 1.3);
        let k = 5.523;
        sink.BeginFigure(left, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2::new(ICON_CX - 10.0, ICON_CY - 1.3 + k),
            point2: Vector2::new(ICON_CX - k, ICON_CY + 8.7),
            point3: bottom,
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2::new(ICON_CX + k, ICON_CY + 8.7),
            point2: Vector2::new(ICON_CX + 10.0, ICON_CY - 1.3 + k),
            point3: right,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geometry)
    }
}

/// One sound-wave arc to the right of the mic: a cubic from -33° to +33° on a
/// circle centred at (42.8, 31.4); `radius` is 14.2 (inner) or 18.2 (outer).
fn build_wave(factory: &ID2D1Factory, radius: f32) -> WinResult<ID2D1PathGeometry> {
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let cx = 42.8f32;
        let cy = 31.4f32;
        let half_angle = 33.0f32.to_radians();
        let (sin_a, cos_a) = half_angle.sin_cos();
        let k = (4.0 / 3.0) * (half_angle / 2.0).tan() * radius;
        let start = Vector2::new(cx + radius * cos_a, cy - radius * sin_a);
        let end = Vector2::new(cx + radius * cos_a, cy + radius * sin_a);
        sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2::new(start.X + k * sin_a, start.Y + k * cos_a),
            point2: Vector2::new(end.X + k * sin_a, end.Y - k * cos_a),
            point3: end,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geometry)
    }
}

// ---------------------------------------------------------------------------
// Drawing helpers
// ---------------------------------------------------------------------------

fn color(rgb: [u8; 3], alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: rgb[0] as f32 / 255.0,
        g: rgb[1] as f32 / 255.0,
        b: rgb[2] as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        (x as f32 * (1.0 - t) + y as f32 * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])]
}

fn solid(rt: &ID2D1RenderTarget, color: D2D1_COLOR_F) -> WinResult<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&color, None) }
}

/// Draw the loudness fill only inside the pill's rounded silhouette.
///
/// A plain `FillRoundedRectangle` is not enough: when a fill is only a few DIPs
/// wide, Direct2D must shrink its corner radii to at most half the width. That
/// makes the left corners rounder than the outer pill at exactly the point
/// where the fill is supposed to tuck in behind the outer curve, so the fill
/// can visibly poke outside the frame. Clipping the whole fill to the body's
/// rounded-rectangle geometry fixes this for every percentage and every
/// user-selected corner radius while keeping the rounded right cap.
///
/// The geometric mask is passed through `D2D1_LAYER_PARAMETERS`'s
/// `ManuallyDrop` field, so it is explicitly released after `PopLayer` (and if
/// `PushLayer` fails) to avoid leaking a COM reference per frame.
fn fill_clipped_to_pill(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    clip: &D2D1_ROUNDED_RECT,
    fill: &D2D1_ROUNDED_RECT,
    brush: &ID2D1LinearGradientBrush,
) -> WinResult<()> {
    unsafe {
        let geometry: ID2D1Geometry = factory.CreateRoundedRectangleGeometry(clip)?.cast()?;
        let layer = rt.CreateLayer(None)?;
        let mut params = D2D1_LAYER_PARAMETERS {
            contentBounds: D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: LOGICAL_WIDTH,
                bottom: LOGICAL_HEIGHT,
            },
            geometricMask: ManuallyDrop::new(Some(geometry)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        // ID2D1RenderTarget's 1.0 PushLayer/PopLayer methods return void;
        // Direct2D reports any layer failure via EndDraw. Always balance the
        // push with a pop so the main draw pass remains well-formed.
        rt.PushLayer(&params, &layer);
        rt.FillRoundedRectangle(fill, brush);
        rt.PopLayer();
        ManuallyDrop::drop(&mut params.geometricMask);
        Ok(())
    }
}

/// White -> transparent linear gradient (glass sheen).
fn linear_fade_brush(
    rt: &ID2D1RenderTarget,
    start: (f32, f32),
    end: (f32, f32),
    alpha: f32,
) -> WinResult<ID2D1LinearGradientBrush> {
    linear_gradient_brush(
        rt,
        start,
        end,
        &[
            (0.0, color([255, 255, 255], alpha)),
            (1.0, color([255, 255, 255], 0.0)),
        ],
    )
}

/// A two-or-more-stop linear gradient between two logical canvas points.
fn linear_gradient_brush(
    rt: &ID2D1RenderTarget,
    start: (f32, f32),
    end: (f32, f32),
    stops: &[(f32, D2D1_COLOR_F)],
) -> WinResult<ID2D1LinearGradientBrush> {
    unsafe {
        let native_stops: Vec<D2D1_GRADIENT_STOP> = stops
            .iter()
            .map(|&(position, color)| D2D1_GRADIENT_STOP { position, color })
            .collect();
        let collection =
            rt.CreateGradientStopCollection(&native_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        rt.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2::new(start.0, start.1),
                endPoint: Vector2::new(end.0, end.1),
            },
            None,
            &collection,
        )
    }
}

/// Accent radial glow: opaque-ish at the icon, fading to zero at `radius`.
fn radial_glow_brush(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    accent: [u8; 3],
    strength: f32,
) -> WinResult<windows::Win32::Graphics::Direct2D::ID2D1RadialGradientBrush> {
    unsafe {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color(accent, strength),
            },
            D2D1_GRADIENT_STOP {
                position: 0.5,
                color: color(accent, strength * 0.38),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color(accent, 0.0),
            },
        ];
        let collection =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        rt.CreateRadialGradientBrush(
            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: Vector2::new(cx, cy),
                gradientOriginOffset: Vector2::new(0.0, 0.0),
                radiusX: radius,
                radiusY: radius,
            },
            None,
            &collection,
        )
    }
}

// ---------------------------------------------------------------------------
// Pixel read-back + analytic soft shadow
// ---------------------------------------------------------------------------

/// Lock the WIC bitmap, copy tightly packed rows, and return BGRA pixels.
fn read_back(bitmap: &IWICBitmap, width: u32, height: u32) -> Result<Vec<u8>, RenderError> {
    unsafe {
        let rect = WICRect {
            X: 0,
            Y: 0,
            Width: width as i32,
            Height: height as i32,
        };
        let lock: IWICBitmapLock = bitmap
            .Lock(&rect, WICBitmapLockWrite.0 as u32)
            .map_err(|e| RenderError::win("IWICBitmap::Lock", e))?;
        let stride = lock
            .GetStride()
            .map_err(|e| RenderError::win("IWICBitmapLock::GetStride", e))?
            as usize;
        let mut buffer_size = 0u32;
        let mut data = std::ptr::null_mut::<u8>();
        lock.GetDataPointer(&mut buffer_size, &mut data)
            .map_err(|e| RenderError::win("IWICBitmapLock::GetDataPointer", e))?;
        let row_bytes = width as usize * 4;
        if data.is_null() || (buffer_size as usize) < row_bytes * height as usize {
            return Err(RenderError::msg(
                "read_back",
                "WIC returned a short pixel buffer",
            ));
        }
        let mut out = vec![0u8; row_bytes * height as usize];
        if stride == row_bytes {
            std::ptr::copy_nonoverlapping(data, out.as_mut_ptr(), out.len());
        } else {
            for y in 0..height as usize {
                std::ptr::copy_nonoverlapping(
                    data.add(y * stride),
                    out.as_mut_ptr().add(y * row_bytes),
                    row_bytes,
                );
            }
        }
        // `lock` is dropped here, releasing the WIC bitmap lock.
        Ok(out)
    }
}

/// Signed distance to a rounded rectangle (negative inside), logical px.
fn rounded_rect_sdf(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
) -> f32 {
    let qx = (px - cx).abs() - (half_w - radius);
    let qy = (py - cy).abs() - (half_h - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Composite the soft drop shadow *under* the already-rendered badge layer.
///
/// * Shadow shape = the pill shifted down by `SHADOW_DY`.
/// * Falloff = raised cosine over `SHADOW_RADIUS`, exact zero at the safety
///   margin, so the outermost pixel ring stays fully transparent at every
///   tested scale.
/// * The shadow is faded out underneath the solid part of the pill
///   (`smoothstep(-0.9, 0.25, sdf)`), so the pill's interior stays at the
///   specified 94 % alpha instead of becoming ~96.5 %; right outside the edge
///   the shadow is at full strength, giving a crisp contact shadow.
/// * Shadow colour is black, so premultiplied RGB of the layer is unchanged;
///   only alpha grows: `a' = a + s * (1 - a)`.
fn composite_shadow(pixels: &mut [u8], width: u32, height: u32, peak_alpha: f32, body_radius: f32) {
    let w = width as usize;
    let h = height as usize;
    // Map pixels to the logical canvas so the outer ring is always alpha 0
    // for every scale >= 1.0 (even when the pixel size was rounded).
    let sx = width as f32 / LOGICAL_WIDTH;
    let sy = height as f32 / LOGICAL_HEIGHT;
    let (bcx, bcy) = BODY.center();
    let shadow_cx = bcx;
    let shadow_cy = bcy + SHADOW_DY;
    let half_w = BODY.w * 0.5;
    let half_h = BODY.h * 0.5;

    for y in 0..h {
        let py = (y as f32 + 0.5) / sy;
        let row = y * w * 4;
        for x in 0..w {
            let px = (x as f32 + 0.5) / sx;
            let d = rounded_rect_sdf(px, py, shadow_cx, shadow_cy, half_w, half_h, body_radius);
            if d >= SHADOW_RADIUS {
                continue;
            }
            let falloff = if d <= 0.0 {
                1.0
            } else {
                let t = d / SHADOW_RADIUS;
                0.5 * (1.0 + (PI * t).cos())
            };
            // 0 deep inside the pill, 1 from ~0.25 logical px outside onwards.
            let under_pill = smoothstep(-0.9, 0.25, d);
            let s = peak_alpha * falloff * under_pill;
            if s <= 1.0 / 512.0 {
                continue;
            }
            let i = row + x * 4;
            let a = pixels[i + 3] as f32 / 255.0;
            let out_a = a + s * (1.0 - a);
            pixels[i + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

// ---------------------------------------------------------------------------
// Tests for pure helpers (the live renderer is also exercised by the
// `overlay-demo` preview/self-check tool in `experiments/overlay-demo`).
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_metadata() {
        assert_eq!(BadgeState::from_key("Muted"), Some(BadgeState::Muted));
        assert_eq!(BadgeState::from_key(" LIVE "), Some(BadgeState::Live));
        assert_eq!(BadgeState::from_key("error"), Some(BadgeState::Error));
        assert_eq!(BadgeState::from_key("wat"), None);
        assert_eq!(BadgeState::Muted.title(), "已静音");
        assert_eq!(BadgeState::Muted.subtitle(), "可以放心交谈");
        assert_eq!(BadgeState::Live.subtitle(), "正在使用麦克风");
        assert_eq!(BadgeState::Error.accent(), [0xFF, 0xB4, 0x54]);
    }

    #[test]
    fn theme_catalog_keeps_original_and_adds_bright_small_radius_themes() {
        assert_eq!(OverlayTheme::default(), OverlayTheme::Midnight);
        assert_eq!(OverlayTheme::ALL.len(), 3);
        assert_eq!(
            OverlayTheme::from_key("Midnight"),
            Some(OverlayTheme::Midnight)
        );
        assert_eq!(
            OverlayTheme::from_key(" DAYLIGHT "),
            Some(OverlayTheme::Daylight)
        );
        assert_eq!(OverlayTheme::from_key("aurora"), Some(OverlayTheme::Aurora));
        assert_eq!(OverlayTheme::from_key("neon"), None);

        // Original design is untouched and remains the largest radius.
        assert_eq!(OverlayTheme::Midnight.body_radius(), 22.0);
        assert_eq!(OverlayTheme::Midnight.default_corner_radius(), 22);
        for theme in [OverlayTheme::Daylight, OverlayTheme::Aurora] {
            let radius = theme.body_radius();
            assert!(
                radius <= 12.0,
                "{} radius {radius} should be visibly tighter",
                theme.key()
            );
            assert!(radius < OverlayTheme::Midnight.body_radius());
            assert_eq!(theme.default_corner_radius(), 12);
            assert_ne!(
                theme.spec().bg_top,
                theme.spec().bg_bottom,
                "new themes use a glass gradient"
            );
        }
        for theme in OverlayTheme::ALL {
            assert_eq!(theme.default_corner_radius() as f32, theme.body_radius());
        }
        assert_eq!(MIN_CORNER_RADIUS, 0.0);
        assert!((MAX_CORNER_RADIUS - BODY.h * 0.5).abs() < f32::EPSILON);
        // The new palettes are clearly brighter than the old charcoal glass.
        let lum = |c: [u8; 3]| c[0] as f32 * 0.2126 + c[1] as f32 * 0.7152 + c[2] as f32 * 0.0722;
        assert!(lum(OverlayTheme::Daylight.spec().bg_top) > 200.0);
        assert!(
            lum(OverlayTheme::Aurora.spec().bg_top) > lum(OverlayTheme::Midnight.spec().bg_top)
        );
        assert_eq!(
            OverlayTheme::Daylight.spec().accent(BadgeState::Live),
            [0x08, 0xA6, 0x8C]
        );
        assert_eq!(
            OverlayTheme::Aurora.spec().accent(BadgeState::Live),
            [0x57, 0xF2, 0xC4]
        );
    }

    #[test]
    fn level_visualization_catalog() {
        assert_eq!(LevelVisualization::default(), LevelVisualization::Both);
        assert_eq!(LevelVisualization::ALL.len(), 4);
        for mode in LevelVisualization::ALL {
            assert_eq!(LevelVisualization::from_key(mode.key()), Some(mode));
            assert_eq!(
                mode.shows_halo(),
                matches!(mode, LevelVisualization::Halo | LevelVisualization::Both)
            );
            assert_eq!(
                mode.shows_fill(),
                matches!(mode, LevelVisualization::Fill | LevelVisualization::Both)
            );
        }
        assert!(!LevelVisualization::Off.shows_halo());
        assert!(!LevelVisualization::Off.shows_fill());
        assert!(LevelVisualization::Halo.shows_halo());
        assert!(LevelVisualization::Fill.shows_fill());
        assert_eq!(
            LevelVisualization::from_key("glow"),
            Some(LevelVisualization::Halo)
        );
        assert_eq!(
            LevelVisualization::from_key("bar"),
            Some(LevelVisualization::Fill)
        );
        assert_eq!(LevelVisualization::from_key("loud"), None);
    }

    #[test]
    fn shadow_alpha_is_zero_at_safety_margin() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let width = (LOGICAL_WIDTH * scale).round() as u32;
            let height = (LOGICAL_HEIGHT * scale).round() as u32;
            let mut pixels = vec![0u8; width as usize * height as usize * 4];
            composite_shadow(
                &mut pixels,
                width,
                height,
                0.40,
                OverlayTheme::Midnight.body_radius(),
            );
            // outermost pixel ring must be fully transparent
            for x in 0..width {
                for y in [0, height - 1] {
                    let i = ((y * width + x) * 4 + 3) as usize;
                    assert_eq!(pixels[i], 0, "scale {scale}: top/bottom ring at ({x},{y})");
                }
            }
            for y in 0..height {
                for x in [0, width - 1] {
                    let i = ((y * width + x) * 4 + 3) as usize;
                    assert_eq!(pixels[i], 0, "scale {scale}: left/right ring at ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn rounded_rect_sdf_signs() {
        assert!(rounded_rect_sdf(110.0, 35.5, 110.0, 35.5, 102.0, 25.0, 22.0) < 0.0);
        assert!(rounded_rect_sdf(110.0, 0.0, 110.0, 35.5, 102.0, 25.0, 22.0) > 0.0);
        assert!((rounded_rect_sdf(8.0, 35.5, 110.0, 35.5, 102.0, 25.0, 22.0)).abs() < 1e-4);
    }
}
