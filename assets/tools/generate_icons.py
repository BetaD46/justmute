#!/usr/bin/env python3
"""Generate the JustMute application and tray icon set.

Everything is drawn from vector geometry with signed distance fields at a
per-size supersampled master, then area-averaged down to the exact target
size.  No frame is a rescaled copy of another frame.

Usage (from anywhere):
    python assets/tools/generate_icons.py              # build everything
    python assets/tools/generate_icons.py --verify-only

Outputs
    assets/app.ico                        16, 20, 24, 32, 40, 48, 64, 128, 256
    assets/tray-on.ico                    16, 20, 24, 32
    assets/tray-off.ico                   16, 20, 24, 32
    assets/tray-error.ico                 16, 20, 24, 32
    assets/preview/*.png                  exact-size frames + review sheets

Requirements: Python 3.10+, Pillow, numpy.
"""
from __future__ import annotations

import argparse
import io
import math
import os
import struct
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable, Sequence

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

# --------------------------------------------------------------------------
# Paths & constants
# --------------------------------------------------------------------------
ASSETS_DIR = Path(__file__).resolve().parent.parent
PREVIEW_DIR = ASSETS_DIR / "preview"

APP_SIZES: tuple[int, ...] = (16, 20, 24, 32, 40, 48, 64, 128, 256)
TRAY_SIZES: tuple[int, ...] = (16, 20, 24, 32)

# Brand palette (single source of truth for code, README and previews).
MINT = "#5BE7A9"
CORAL = "#FF5D6C"
AMBER = "#FFB454"
SLATE_TOP = "#283449"
SLATE_BOTTOM = "#10141D"
RIM_TINT = "#DCE7F7"

# State -> accent colour used for the microphone glyph, glow and (for the
# error state) the alert badge.  The app's mute slash is always coral.
ACCENT = {
    "app": MINT,
    "tray-on": MINT,
    "tray-off": CORAL,
    "tray-error": AMBER,
}


def badge_config(size: int) -> dict:
    """Error badge geometry: amber microphone + "!" badge in the top-right.

    An alternative where the exclamation mark replaced the capsule was
    prototyped and rejected — at 16 px the cradle + bar read as a trident.
    The badge keeps the microphone silhouette intact at every size.
    """
    if size <= 20:
        return dict(
            mic_scale=0.78, mic_dx=-0.078, mic_dy=0.075,
            cx=0.705, cy=0.272, r=0.178, halo_gap=0.040,
            bar_top=-0.080, bar_bot=-0.016, bar_hw=0.035,
            dot_cy=0.084, dot_r=0.041,
        )
    return dict(
        mic_scale=0.80, mic_dx=-0.065, mic_dy=0.062,
        cx=0.702, cy=0.292, r=0.172, halo_gap=0.046,
        bar_top=-0.088, bar_bot=-0.014, bar_hw=0.030,
        dot_cy=0.090, dot_r=0.036,
    )


# --------------------------------------------------------------------------
# Small colour / math helpers
# --------------------------------------------------------------------------
def rgb(hex_colour: str) -> np.ndarray:
    h = hex_colour.lstrip("#")
    return np.array([int(h[i : i + 2], 16) / 255.0 for i in (0, 2, 4)], dtype=np.float32)


def _smoothstep(t: np.ndarray) -> np.ndarray:
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _mix(a: np.ndarray, b: np.ndarray, t) -> np.ndarray:
    """Mix colour ``a`` towards ``b`` by a scalar or per-pixel array ``t``."""
    t = np.asarray(t, dtype=np.float32)
    if t.ndim == 0:
        return a + (b - a) * t
    return a + (b - a) * t[..., None]


# --------------------------------------------------------------------------
# Vector geometry as signed distance fields (normalised 0..1 canvas units)
# --------------------------------------------------------------------------
def _grid(S: int) -> tuple[np.ndarray, np.ndarray]:
    """Pixel-centre coordinates in 0..1 for an S x S master."""
    c = (np.arange(S, dtype=np.float32) + 0.5) / S
    X, Y = np.meshgrid(c, c)
    return X, Y


def _coverage(sdf: np.ndarray, S: int) -> np.ndarray:
    """Analytic one-master-pixel antialiased coverage of an SDF."""
    return np.clip(0.5 - sdf * S, 0.0, 1.0).astype(np.float32)


def sd_circle(X: np.ndarray, Y: np.ndarray, cx: float, cy: float, r: float) -> np.ndarray:
    return np.hypot(X - cx, Y - cy) - r


def sd_segment(
    X: np.ndarray, Y: np.ndarray, ax: float, ay: float, bx: float, by: float
) -> np.ndarray:
    pax, pay = X - ax, Y - ay
    bax, bay = bx - ax, by - ay
    h = np.clip((pax * bax + pay * bay) / (bax * bax + bay * bay + 1e-12), 0.0, 1.0)
    return np.hypot(pax - bax * h, pay - bay * h)


def sd_round_box(
    X: np.ndarray,
    Y: np.ndarray,
    cx: float,
    cy: float,
    hw: float,
    hh: float,
    r: float,
) -> np.ndarray:
    qx = np.abs(X - cx) - (hw - r)
    qy = np.abs(Y - cy) - (hh - r)
    return (
        np.hypot(np.maximum(qx, 0.0), np.maximum(qy, 0.0))
        + np.minimum(np.maximum(qx, qy), 0.0)
        - r
    )


def sd_cradle(X: np.ndarray, Y: np.ndarray, cx: float, cy: float, R: float) -> np.ndarray:
    """Distance to the bottom half of a circle, round caps included."""
    dx, dy = X - cx, Y - cy
    rho = np.hypot(dx, dy)
    on_arc = dy >= 0.0
    d_ring = np.abs(rho - R)
    d_end = np.minimum(np.hypot(dx - R, dy), np.hypot(dx + R, dy))
    return np.where(on_arc, d_ring, d_end)


@dataclass(frozen=True)
class MicGeo:
    """Microphone proportions in normalised canvas units."""

    cap_w: float  # capsule width
    cap_top: float  # capsule top edge
    cap_h: float  # capsule height
    cradle_cy: float  # centre of the U-shaped cradle
    cradle_R: float  # centre-line radius of the cradle
    cradle_w: float  # cradle stroke width
    stem_w: float  # stem stroke width
    base_y: float  # centre-line of the base bar
    base_half: float  # half length (centre-line) of the base bar
    base_w: float  # base stroke width


# Two optical sizes: the small cut is bolder so 16 px keeps clear counters.
MIC_SMALL = MicGeo(
    cap_w=0.310, cap_top=0.090, cap_h=0.480,
    cradle_cy=0.410, cradle_R=0.245, cradle_w=0.094,
    stem_w=0.096, base_y=0.846, base_half=0.185, base_w=0.100,
)
MIC_REGULAR = MicGeo(
    cap_w=0.300, cap_top=0.105, cap_h=0.475,
    cradle_cy=0.445, cradle_R=0.235, cradle_w=0.084,
    stem_w=0.086, base_y=0.855, base_half=0.180, base_w=0.092,
)


def geometry_for(size: int) -> MicGeo:
    return MIC_SMALL if size <= 20 else MIC_REGULAR


def sd_mic(
    X: np.ndarray,
    Y: np.ndarray,
    geo: MicGeo,
    *,
    with_capsule: bool = True,
    scale: float = 1.0,
    dx: float = 0.0,
    dy: float = 0.0,
) -> np.ndarray:
    """Union SDF of capsule + cradle + stem + base (round caps throughout)."""
    if scale != 1.0 or dx != 0.0 or dy != 0.0:
        Xt = 0.5 + (X - 0.5 - dx) / scale
        Yt = 0.5 + (Y - 0.5 - dy) / scale
    else:
        Xt, Yt = X, Y
    d = sd_cradle(Xt, Yt, 0.5, geo.cradle_cy, geo.cradle_R) - geo.cradle_w / 2.0
    if with_capsule:
        d = np.minimum(
            d,
            sd_round_box(
                Xt, Yt, 0.5, geo.cap_top + geo.cap_h / 2.0,
                geo.cap_w / 2.0, geo.cap_h / 2.0, geo.cap_w / 2.0,
            ),
        )
    # The stem starts inside the lower cradle stroke (not at the cradle centre),
    # so the counters stay clean and a diagonal knockout never leaves a notch.
    stem_y0 = geo.cradle_cy + geo.cradle_R - 0.030
    d = np.minimum(d, sd_segment(Xt, Yt, 0.5, stem_y0, 0.5, geo.base_y) - geo.stem_w / 2.0)
    d = np.minimum(
        d,
        sd_segment(Xt, Yt, 0.5 - geo.base_half, geo.base_y, 0.5 + geo.base_half, geo.base_y)
        - geo.base_w / 2.0,
    )
    return d * scale


# --------------------------------------------------------------------------
# Supersampling, blur & downsample
# --------------------------------------------------------------------------
def supersample(size: int) -> int:
    if size <= 24:
        return 16
    if size <= 32:
        return 12
    if size <= 48:
        return 10
    if size <= 64:
        return 8
    return 6  # 128 -> 768, 256 -> 1536


def blur_mask(mask: np.ndarray, radius_px: float) -> np.ndarray:
    img = Image.fromarray(np.clip(mask * 255.0 + 0.5, 0, 255).astype(np.uint8), "L")
    img = img.filter(ImageFilter.GaussianBlur(radius=radius_px))
    return np.asarray(img, dtype=np.float32) / 255.0


def downsample(rgb_arr: np.ndarray, alpha: np.ndarray, size: int, ss: int) -> Image.Image:
    """Area-average (exact box filter) in premultiplied alpha to avoid fringes."""
    pm = np.empty((size * ss, size * ss, 4), dtype=np.float32)
    pm[..., :3] = rgb_arr * alpha[..., None]
    pm[..., 3] = alpha
    pm = pm.reshape(size, ss, size, ss, 4).mean(axis=(1, 3))
    a = pm[..., 3]
    out = np.zeros((size, size, 4), dtype=np.float32)
    nz = a > 1e-6
    out[nz, :3] = pm[nz, :3] / a[nz, None]
    out[..., 3] = a
    arr = np.clip(np.rint(out * 255.0), 0, 255).astype(np.uint8)
    arr[arr[..., 3] == 0] = 0
    return Image.fromarray(arr, "RGBA")


# --------------------------------------------------------------------------
# Artwork: tile + microphone + state accents
# --------------------------------------------------------------------------
def _tile_layers(X: np.ndarray, Y: np.ndarray, S: int, variant: str, size: int):
    """Build the rounded dark tile, its gradient, glow and rim."""
    is_app = variant == "app"
    if is_app:
        pad = 0.042 if size < 32 else 0.050
        rad_frac = 0.26
        rim_px = max(0.58, min(2.2, size * 0.0095))
    else:
        pad = 0.024 if size < 24 else 0.028
        rad_frac = 0.255
        rim_px = max(0.72, size * 0.038)

    tw = 1.0 - 2.0 * pad
    tr = rad_frac * tw
    tile_a = _coverage(sd_round_box(X, Y, 0.5, 0.5, tw / 2.0, tw / 2.0, tr), S)

    # Deep slate gradient, slightly cooler at the top-left.
    g = _smoothstep(np.clip((0.40 * X + 0.60 * Y - 0.10) / 0.86, 0.0, 1.0))
    top = rgb(SLATE_TOP)
    bot = rgb(SLATE_BOTTOM)
    col = top[None, None, :] * (1.0 - g[..., None]) + bot[None, None, :] * g[..., None]

    # Soft top-left sheen so the tile reads as a crafted surface, not flat paint.
    sheen = np.exp(-(((X - 0.26) / 0.46) ** 2 + ((Y + 0.05) / 0.38) ** 2))
    col = _mix(col, rgb("#AFC0DB"), 0.11 * sheen)

    # Diffuse state-coloured glow behind the glyph.
    accent = rgb(ACCENT[variant])
    d = np.sqrt((X - 0.5) ** 2 + ((Y - 0.54) * 1.06) ** 2)
    glow_amt = (0.14 if is_app else 0.11) * np.exp(-((d / 0.40) ** 2))
    col = _mix(col, accent, glow_amt)

    # Fine inner rim: catches the light on dark taskbars, frames the tile on light ones.
    rim = rim_px / size
    inner = _coverage(
        sd_round_box(X, Y, 0.5, 0.5, tw / 2.0 - rim, tw / 2.0 - rim, max(tr - rim, 1e-4)), S
    )
    ring = np.clip(tile_a - inner, 0.0, 1.0)
    rim_alpha = ring * (0.38 - 0.27 * np.clip(Y, 0.0, 1.0)) * (0.88 if is_app else 1.0)
    col = _mix(col, rgb(RIM_TINT), rim_alpha)

    return col, tile_a


def _state_colour(Y: np.ndarray, base_hex: str, size: int, y0: float = 0.055, y1: float = 0.94):
    """Vertical gradient that keeps the brand hex at its midpoint."""
    base = rgb(base_hex)
    t = np.clip((Y - y0) / (y1 - y0), 0.0, 1.0)
    amp = 1.0 if size >= 32 else 0.38
    top_col = _mix(base[None, None, :], rgb("#FFFFFF")[None, None, :], 0.20 * amp)
    bot_col = base * (1.0 - 0.10 * amp)
    k1 = np.clip(t / 0.52, 0.0, 1.0)[..., None]
    k2 = np.clip((t - 0.52) / 0.48, 0.0, 1.0)[..., None]
    upper = top_col + (base[None, None, :] - top_col) * k1
    lower = base[None, None, :] + (bot_col[None, None, :] - base[None, None, :]) * k2
    return np.where((t < 0.52)[..., None], upper, lower)


def slash_geometry(variant: str, size: int):
    """(p0, p1, stroke width, knockout gap width) for the 45-degree shear.

    Small sizes use a shorter, bolder shear and a tighter knockout: the
    microphone keeps more of its silhouette at 16 px while the diagonal stays
    unmistakable.  From 40 px up the slash runs almost corner to corner.
    """
    if variant == "app":
        if size >= 40:
            p0, p1 = (0.175, 0.175), (0.825, 0.825)
            w, gap = (0.074 if size >= 48 else 0.078), 0.140
        elif size >= 24:
            p0, p1, w, gap = (0.210, 0.210), (0.790, 0.790), 0.086, 0.140
        else:
            p0, p1, w, gap = (0.230, 0.230), (0.770, 0.770), 0.098, 0.158
    elif variant == "tray-off":
        p0, p1 = (0.150, 0.160), (0.850, 0.860)
        if size >= 24:
            w, gap = 0.085, 0.154
        else:
            w, gap = 0.096, 0.158
    else:
        return None
    return p0, p1, w, gap


def render_frame(variant: str, size: int) -> Image.Image:
    """Render one exact-size RGBA frame for ``variant`` in {"app", tray-*}."""
    if variant not in ACCENT:
        raise ValueError(f"unknown variant {variant!r}")
    is_app = variant == "app"
    ss = supersample(size)
    S = size * ss
    X, Y = _grid(S)

    geo = geometry_for(size)
    col, tile_a = _tile_layers(X, Y, S, variant, size)

    # ---- glyph mask (before state accents) ---------------------------------
    extra_badge = None
    if variant == "tray-error":
        # Full microphone tucked toward the lower-left, amber "!" badge top-right.
        cfg = badge_config(size)
        mic_m = _coverage(
            sd_mic(X, Y, geo, scale=cfg["mic_scale"], dx=cfg["mic_dx"], dy=cfg["mic_dy"]), S
        )
        bcx, bcy, br = cfg["cx"], cfg["cy"], cfg["r"]
        halo = _coverage(sd_circle(X, Y, bcx, bcy, br + cfg["halo_gap"]), S)
        glyph_intact = mic_m * (1.0 - halo)
        badge_fill = _coverage(sd_circle(X, Y, bcx, bcy, br), S)
        bang_bar = _coverage(
            sd_segment(X, Y, bcx, bcy + cfg["bar_top"], bcx, bcy + cfg["bar_bot"]) - cfg["bar_hw"], S
        )
        bang_dot = _coverage(sd_circle(X, Y, bcx, bcy + cfg["dot_cy"], cfg["dot_r"]), S)
        extra_badge = (badge_fill, np.clip(bang_bar + bang_dot, 0.0, 1.0))
    else:
        glyph_intact = _coverage(sd_mic(X, Y, geo), S)

    slash = slash_geometry(variant, size)
    gap_m = None
    if slash is not None:
        (ax, ay), (bx, by), sw, gw = slash
        gap_m = _coverage(sd_segment(X, Y, ax, ay, bx, by) - gw / 2.0, S)
        glyph = glyph_intact * (1.0 - gap_m)
        # The shear band would leave the capsule's lower-left tip as a small
        # floating sliver.  Trim that tip along the band edge so the head is
        # one clean, deliberately sliced shape.
        cap = _coverage(
            sd_round_box(
                X, Y, 0.5, geo.cap_top + geo.cap_h / 2.0,
                geo.cap_w / 2.0, geo.cap_h / 2.0, geo.cap_w / 2.0,
            ),
            S,
        )
        below_band = ((Y - X) - ((ay - ax) + gw / math.sqrt(2.0))) * S
        trim = np.clip(0.5 + below_band, 0.0, 1.0)
        glyph = glyph * (1.0 - cap * trim)
    else:
        glyph = glyph_intact

    accent_hex = ACCENT[variant]
    accent = rgb(accent_hex)

    # ---- luminous edge + drop shadow under the glyph -----------------------
    if size >= 24:
        halo = blur_mask(glyph, 0.038 * S)
        col = _mix(col, accent, np.clip(halo * 0.28, 0.0, 1.0))

        shift = max(1, int(round(0.018 * S)))
        shifted = np.zeros_like(glyph)
        shifted[shift:, :] = glyph[:-shift, :]
        shadow = blur_mask(shifted, 0.016 * S)
        sa = np.clip(shadow * (0.50 if is_app else 0.42), 0.0, 1.0) * tile_a
        col = _mix(col, rgb("#04060A"), sa)

    # ---- glyph fill --------------------------------------------------------
    gcol = _state_colour(Y, accent_hex, size)
    col = _mix(col, gcol, glyph)

    # ---- error badge -------------------------------------------------------
    if extra_badge is not None:
        badge_fill, bang_m = extra_badge
        badge_col = _state_colour(Y, AMBER, size, y0=0.14, y1=0.46)
        col = _mix(col, badge_col, badge_fill)
        col = _mix(col, rgb("#151A23"), bang_m)

    # ---- mute slash --------------------------------------------------------
    if slash is not None:
        (ax, ay), (bx, by), sw, gw = slash
        slash_m = _coverage(sd_segment(X, Y, ax, ay, bx, by) - sw / 2.0, S)
        scol = _state_colour(Y, CORAL, size, y0=0.12, y1=0.94)
        col = _mix(col, scol, slash_m)

    return downsample(col, tile_a, size, ss)


# --------------------------------------------------------------------------
# ICO container: 32-bpp DIB frames (with AND mask) + PNG for the 256 frame
# --------------------------------------------------------------------------
def _png_bytes(img: Image.Image) -> bytes:
    bio = io.BytesIO()
    img.save(bio, format="PNG", optimize=True)
    return bio.getvalue()


def _dib_bytes(img: Image.Image) -> bytes:
    """Standard 32-bpp icon DIB: BITMAPINFOHEADER + bottom-up BGRA + 1-bpp AND mask."""
    arr = np.asarray(img.convert("RGBA"), dtype=np.uint8)
    h, w = arr.shape[:2]
    bgra = np.ascontiguousarray(arr[::-1, :, [2, 1, 0, 3]])
    xor = bgra.tobytes()

    mask_rows: list[bytes] = []
    transparent = (arr[::-1, :, 3] < 128).astype(np.uint8)
    for row in transparent:
        packed = np.packbits(row, bitorder="big").tobytes()
        mask_rows.append(packed + b"\x00" * ((-len(packed)) % 4))
    and_mask = b"".join(mask_rows)

    header = struct.pack(
        "<IiiHHIIiiII",
        40,              # biSize
        w,               # biWidth
        h * 2,           # biHeight: XOR + AND
        1,               # biPlanes
        32,              # biBitCount
        0,               # biCompression = BI_RGB
        len(xor) + len(and_mask),
        0, 0, 0, 0,
    )
    return header + xor + and_mask


def write_ico(path: Path, frames: Sequence[tuple[int, Image.Image]]) -> None:
    """Write a standard multi-resolution .ico with one purpose-rendered frame per size."""
    ordered = sorted(frames, key=lambda f: f[0])
    entries: list[bytes] = []
    blobs: list[bytes] = []
    offset = 6 + 16 * len(ordered)
    for size, img in ordered:
        if img.size != (size, size):
            raise ValueError(f"frame size mismatch: expected {size}, got {img.size}")
        blob = _png_bytes(img) if size >= 256 else _dib_bytes(img)
        dim_byte = 0 if size >= 256 else size  # 0 encodes 256 in ICONDIRENTRY
        entries.append(
            struct.pack("<BBBBHHII", dim_byte, dim_byte, 0, 0, 1, 32, len(blob), offset)
        )
        blobs.append(blob)
        offset += len(blob)
    path.write_bytes(struct.pack("<HHH", 0, 1, len(ordered)) + b"".join(entries) + b"".join(blobs))


# --------------------------------------------------------------------------
# ICO verification (container structure + pixel-exact decode + Windows load)
# --------------------------------------------------------------------------
def parse_ico(path: Path) -> list[dict]:
    data = path.read_bytes()
    reserved, typ, count = struct.unpack_from("<HHH", data, 0)
    if (reserved, typ) != (0, 1):
        raise AssertionError(f"{path.name}: bad ICONDIR header {(reserved, typ)}")
    frames = []
    for i in range(count):
        w_b, h_b, colours, res, planes, bpp, nbytes, off = struct.unpack_from(
            "<BBBBHHII", data, 6 + 16 * i
        )
        w, h = (w_b or 256), (h_b or 256)
        if (w, h) != (h, h):
            raise AssertionError(f"{path.name}: non-square frame {w}x{h}")
        blob = data[off : off + nbytes]
        if len(blob) != nbytes:
            raise AssertionError(f"{path.name}: truncated entry {w}x{h}")
        if blob[:8] == b"\x89PNG\r\n\x1a\n":
            if w != 256 or h != 256:
                raise AssertionError(f"{path.name}: only the 256 frame may be PNG")
            pw, ph = struct.unpack_from(">II", blob, 16)
            if (pw, ph) != (w, h):
                raise AssertionError(f"{path.name}: PNG IHDR {pw}x{ph} != {w}x{h}")
            fmt = "png"
        else:
            size_hdr, bw, bh, planes_h, bits, comp = struct.unpack_from("<IiiHHI", blob, 0)
            if (size_hdr, bw, bh, planes_h, bits, comp) != (40, w, h * 2, 1, 32, 0):
                raise AssertionError(
                    f"{path.name}: unexpected DIB header for {w}x{h}: "
                    f"{(size_hdr, bw, bh, planes_h, bits, comp)}"
                )
            fmt = "dib"
        frames.append(
            dict(size=w, height=h, bpp=bpp, planes=planes, bytes=nbytes, offset=off, format=fmt, blob=blob)
        )
    # The directory must cover the file exactly, with no gaps or overlaps.
    ends = sorted((f["offset"], f["offset"] + f["bytes"]) for f in frames)
    if ends[0][0] != 6 + 16 * count or ends[-1][1] != len(data):
        raise AssertionError(f"{path.name}: payload does not exactly fill the ICO container")
    for (_, e1), (s2, _) in zip(ends, ends[1:]):
        if e1 != s2:
            raise AssertionError(f"{path.name}: overlapping or gapped image payloads")
    return frames


def decode_frame(entry: dict) -> np.ndarray:
    """Independently decode an ICO frame to RGBA uint8, for pixel-exact checking."""
    w = h = entry["size"]
    blob = entry["blob"]
    if entry["format"] == "png":
        return np.asarray(Image.open(io.BytesIO(blob)).convert("RGBA"), dtype=np.uint8)
    xor = np.frombuffer(blob, dtype=np.uint8, count=w * h * 4, offset=40).reshape(h, w, 4)
    rgba = xor[::-1, :, [2, 1, 0, 3]]
    return rgba.copy()


def _windows_load_check(path: Path, sizes: Iterable[int]) -> dict[int, bool]:
    """Best-effort real Win32 check: LoadImageW(LR_LOADFROMFILE) at every size."""
    if sys.platform != "win32":
        return {}
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.windll.user32
    user32.LoadImageW.argtypes = [
        wintypes.HINSTANCE, wintypes.LPCWSTR, wintypes.UINT,
        ctypes.c_int, ctypes.c_int, wintypes.UINT,
    ]
    user32.LoadImageW.restype = wintypes.HANDLE
    user32.DestroyIcon.argtypes = [wintypes.HANDLE]
    user32.DestroyIcon.restype = wintypes.BOOL
    IMAGE_ICON, LR_LOADFROMFILE = 1, 0x0010
    out: dict[int, bool] = {}
    for size in sizes:
        handle = user32.LoadImageW(None, str(path), IMAGE_ICON, size, size, LR_LOADFROMFILE)
        out[size] = bool(handle)
        if handle:
            user32.DestroyIcon(handle)
    return out


def verify_ico(path: Path, expected_sizes: Sequence[int], frames: dict[tuple[str, int], Image.Image]) -> dict:
    entries = parse_ico(path)
    got = [e["size"] for e in entries]
    if got != list(expected_sizes):
        raise AssertionError(f"{path.name}: sizes {got} != expected {list(expected_sizes)}")
    # Pixel-compare every decoded frame against the freshly rendered master frame.
    variant = "app" if path.name == "app.ico" else path.stem  # tray-on / tray-off / tray-error
    for entry in entries:
        size = entry["size"]
        decoded = decode_frame(entry)
        want = np.asarray(frames[(variant, size)].convert("RGBA"), dtype=np.uint8)
        if not np.array_equal(decoded, want):
            diff = np.abs(decoded.astype(np.int16) - want.astype(np.int16))
            raise AssertionError(
                f"{path.name}: frame {size} differs from render (max diff {diff.max()}, "
                f"pixels {int((diff != 0).any(axis=2).sum())})"
            )
    # Pillow must also be able to open the container and see every size.
    with Image.open(path) as im:
        pil_sizes = sorted(s[0] for s in im.ico.sizes())
        if pil_sizes != list(expected_sizes):
            raise AssertionError(f"{path.name}: Pillow sees {pil_sizes}, expected {list(expected_sizes)}")
    win = _windows_load_check(path, expected_sizes)
    return {
        "file": path.name,
        "bytes": path.stat().st_size,
        "frames": [
            {"size": e["size"], "encoding": e["format"], "bpp": e["bpp"], "bytes": e["bytes"]}
            for e in entries
        ],
        "pillow_sizes": pil_sizes,
        "win32_load": win,
    }


# --------------------------------------------------------------------------
# Review-sheet helpers: type, backdrop, 2x UI board, icon pasting
# --------------------------------------------------------------------------
FONT_FILES = {
    "regular": "segoeui.ttf",
    "semibold": "seguisb.ttf",
    "bold": "segoeuib.ttf",
    "mono": "consola.ttf",
    "monob": "consolab.ttf",
}
_FONT_CACHE: dict[tuple[str, float], ImageFont.FreeTypeFont] = {}


def _system_font_path(weight: str) -> Path | None:
    candidates = []
    windir = os.environ.get("WINDIR") or os.environ.get("SystemRoot") or r"C:\Windows"
    candidates.append(Path(windir) / "Fonts")
    local = os.environ.get("LOCALAPPDATA")
    if local:
        candidates.append(Path(local) / "Microsoft" / "Windows" / "Fonts")
    for folder in candidates:
        p = folder / FONT_FILES.get(weight, FONT_FILES["regular"])
        if p.exists():
            return p
    return None


def _font(weight: str, px: float):
    key = (weight, round(float(px), 2))
    if key not in _FONT_CACHE:
        path = _system_font_path(weight)
        if path is not None:
            _FONT_CACHE[key] = ImageFont.truetype(str(path), px)
        else:  # non-Windows fallback so the generator still completes
            try:
                _FONT_CACHE[key] = ImageFont.load_default(size=px)
            except TypeError:
                _FONT_CACHE[key] = ImageFont.load_default()
    return _FONT_CACHE[key]


def _preview_backdrop(w: int, h: int, k: int, top: str, bottom: str, blobs) -> Image.Image:
    """Vertical gradient + soft colour blooms, rendered directly at kx resolution."""
    W, H = w * k, h * k
    X = np.linspace(0.0, w, W, dtype=np.float32)[None, :]
    Y = np.linspace(0.0, h, H, dtype=np.float32)[:, None]
    t = np.clip(Y / max(h - 1, 1), 0.0, 1.0)
    col = rgb(top)[None, None, :] * (1.0 - t[..., None]) + rgb(bottom)[None, None, :] * t[..., None]
    col = np.broadcast_to(col, (H, W, 3)).astype(np.float32).copy()
    for bx, by, brx, bry, colour, alpha in blobs:
        g = np.exp(-(((X - bx) / brx) ** 2 + ((Y - by) / bry) ** 2)) * alpha
        col = col + (rgb(colour)[None, None, :] - col) * g[..., None]
    return Image.fromarray(np.clip(np.rint(col * 255.0), 0, 255).astype(np.uint8), "RGB")


class Board:
    """Small 2x-supersampled presentation board; coordinates are final pixels."""

    def __init__(self, w: int, h: int, top: str, bottom: str, blobs=()):
        self.w, self.h, self.k = w, h, 2
        self.img = _preview_backdrop(w, h, self.k, top, bottom, blobs)
        self.d = ImageDraw.Draw(self.img)

    def _f(self, weight: str, px: float):
        return _font(weight, px * self.k)

    def width(self, s: str, weight: str = "regular", px: float = 14, tracking: float = 0.0) -> float:
        f = self._f(weight, px)
        return (sum(f.getlength(ch) for ch in s) + tracking * self.k * max(0, len(s) - 1)) / self.k

    def text(self, x: float, y: float, s: str, weight: str = "regular", px: float = 14,
             fill: str = "#FFFFFF", anchor: str = "ls", tracking: float = 0.0) -> float:
        """Draw text; x,y are final pixels, y is the baseline for anchor ending in 's'."""
        k = self.k
        f = self._f(weight, px)
        if tracking == 0.0:
            self.d.text((x * k, y * k), s, font=f, fill=fill, anchor=anchor)
            return f.getlength(s) / k
        total = sum(f.getlength(ch) for ch in s) + tracking * k * max(0, len(s) - 1)
        xx = x * k
        if anchor[0] == "m":
            xx -= total / 2.0
        elif anchor[0] == "r":
            xx -= total
        for ch in s:
            self.d.text((xx, y * k), ch, font=f, fill=fill, anchor="l" + anchor[1])
            xx += f.getlength(ch) + tracking * k
        return total / k

    def rrect(self, x0: float, y0: float, x1: float, y1: float, r: float,
              fill: str | None = None, outline: str | None = None, width: float = 1.0) -> None:
        k = self.k
        self.d.rounded_rectangle(
            [round(x0 * k), round(y0 * k), round(x1 * k), round(y1 * k)],
            radius=round(r * k), fill=fill, outline=outline,
            width=max(1, round(width * k)) if outline else 0,
        )

    def line(self, x0: float, y0: float, x1: float, y1: float, fill: str, width: float = 1.0) -> None:
        k = self.k
        self.d.line([(round(x0 * k), round(y0 * k)), (round(x1 * k), round(y1 * k))],
                    fill=fill, width=max(1, round(width * k)))

    def dot(self, cx: float, cy: float, r: float, fill: str) -> None:
        k = self.k
        self.d.ellipse([round((cx - r) * k), round((cy - r) * k), round((cx + r) * k), round((cy + r) * k)], fill=fill)

    def finish(self) -> Image.Image:
        return self.img.resize((self.w, self.h), Image.Resampling.LANCZOS)


def _paste_icon(dst: Image.Image, icon: Image.Image, x: float, y: float, anchor: str = "lt") -> None:
    w, h = icon.size
    if anchor == "lt":
        px, py = x, y
    elif anchor == "mm":
        px, py = x - w / 2.0, y - h / 2.0
    elif anchor == "mb":
        px, py = x - w / 2.0, y - h
    elif anchor == "mt":
        px, py = x - w / 2.0, y
    else:
        raise ValueError(f"unknown anchor {anchor!r}")
    dst.paste(icon, (int(round(px)), int(round(py))), icon)


def _pill(b: Board, x: float, cy: float, height: float, swatch, label: str, value: str,
          *, fill: str, outline: str, label_fill: str, value_fill: str,
          swatch_kind: str = "dot", swatch_bottom: str | None = None) -> float:
    """Draw a small palette chip; returns its width."""
    name_w = b.width(label, "semibold", 12.5)
    val_w = b.width(value, "mono", 11.5) if value else 0.0
    sw = 16.0 if swatch_kind == "square" else 9.0
    pad_l, pad_r, gap = 12.0, 14.0, 8.0
    w = pad_l + sw + gap + name_w + (6.0 + val_w if value else 0.0) + pad_r
    b.rrect(x, cy - height / 2, x + w, cy + height / 2, height / 2, fill=fill, outline=outline, width=1.2)
    sx = x + pad_l
    if swatch_kind == "square":
        b.rrect(sx, cy - 8, sx + 16, cy + 8, 5, fill=swatch, outline="#4A5A72", width=1.0)
        if swatch_bottom:
            b.rrect(sx + 1.5, cy + 1.5, sx + 14.5, cy + 7.0, 3.2, fill=swatch_bottom)
    else:
        b.dot(sx + 4.5, cy, 4.5, swatch)
    tx = sx + sw + gap
    b.text(tx, cy + 4.5, label, "semibold", 12.5, label_fill)
    if value:
        b.text(tx + name_w + 6, cy + 4.5, value, "mono", 11.5, value_fill)
    return w


def _paste_actual_rows(out: Image.Image, frames, variant: str, center_x: float, center_y: float,
                       sizes: Sequence[int], gap: float) -> list[float]:
    """Paste exact-size frames centred on a row; return each frame's centre x."""
    total = sum(sizes) + gap * (len(sizes) - 1)
    x = center_x - total / 2.0
    centres: list[float] = []
    for s in sizes:
        _paste_icon(out, frames[(variant, s)], x + s / 2.0, center_y, "mm")
        centres.append(x + s / 2.0)
        x += s + gap
    return centres


# --------------------------------------------------------------------------
# Tray review sheet: three states × dark/light taskbars, 4x nearest zoom
# --------------------------------------------------------------------------
def preview_tray(frames: dict[tuple[str, int], Image.Image]) -> Image.Image:
    W, H = 1360, 684
    b = Board(W, H, "#131821", "#080B10", blobs=[
        (130, 10, 430, 210, MINT, 0.050),
        (1240, 690, 420, 200, AMBER, 0.035),
        (860, -40, 320, 160, CORAL, 0.028),
    ])

    # Header ----------------------------------------------------------------
    b.text(64, 74, "JUSTMUTE  /  TRAY ICON SET", "semibold", 12.5, MINT, tracking=2.4)
    b.text(64, 126, "Three states, two taskbars", "bold", 41, "#F5F7FA")
    b.text(
        64, 160,
        "Nearest-neighbor 4× previews of the 32 px frames, plus true 16 / 20 / 24 / 32 px renders under each state.",
        "regular", 15, "#8E9BB0",
    )

    # Palette chips, right-aligned with the title block ----------------------
    chip_h = 32.0
    chips = [("Mint", MINT, "#5BE7A9", "dot"), ("Coral", CORAL, "#FF5D6C", "dot"), ("Amber", AMBER, "#FFB454", "dot")]
    widths = []
    for name, col, val, kind in chips:
        widths.append(12 + (16 if kind == "square" else 9) + 8 + b.width(name, "semibold", 12.5) + 6
                      + b.width(val, "mono", 11.5) + 14)
    cx = 1296 - (sum(widths) + 10 * (len(chips) - 1))
    for (name, col, val, kind), w in zip(chips, widths):
        _pill(b, cx, 108, chip_h, col, name, val,
              fill="#151A23", outline="#2A3241", label_fill="#E8EDF5", value_fill="#8E9BB0", swatch_kind=kind)
        cx += w + 10

    # Two taskbar panels ------------------------------------------------------
    panel_top, panel_bottom = 186, 600
    panel_w = 604
    states = [("ON", "Microphone live", MINT), ("MUTED", "Microphone muted", CORAL), ("ERROR", "Microphone unavailable", AMBER)]
    panels = [
        dict(x=64, label="DARK TASKBAR", bg="#14171D", border="#28303D",
             label_fill="#EEF2F8", meta_fill="#8592A6", divider="#262E3A",
             name_fill="#F2F5FA", caption_fill="#8E9BB0", size_fill="#7C8A9E"),
        dict(x=692, label="LIGHT TASKBAR", bg="#F3F5F8", border="#D9DFE8",
             label_fill="#182030", meta_fill="#6E7A8D", divider="#DEE3EA",
             name_fill="#141B29", caption_fill="#687589", size_fill="#7A8698"),
    ]
    for p in panels:
        px = p["x"]
        b.rrect(px, panel_top, px + panel_w, panel_bottom, 22, fill=p["bg"], outline=p["border"], width=1.5)
        b.text(px + 30, 220, p["label"], "semibold", 12.5, p["label_fill"], tracking=2.2)
        b.text(px + panel_w - 30, 220, "surface " + p["bg"], "mono", 11.5, p["meta_fill"], anchor="rs")
        b.line(px + 30, 240, px + panel_w - 30, 240, p["divider"], 1.0)

        col_w = (panel_w - 60) / 3.0
        for i, (name, caption, colour) in enumerate(states):
            center = px + 30 + col_w * (i + 0.5)
            variant = ("tray-on", "tray-off", "tray-error")[i]

            # State name with coloured bullet.  (Icons are pasted once the board
            # has been flattened, so the enlarged views stay crisp nearest-neighbor.)
            name_w = b.width(name, "bold", 18, tracking=1.6)
            total = 8 + 10 + name_w
            n0 = center - total / 2.0
            b.dot(n0 + 4, 410, 4.2, colour)
            b.text(n0 + 18, 417, name, "bold", 18, p["name_fill"], tracking=1.6)
            b.text(center, 442, caption, "regular", 13.5, p["caption_fill"], anchor="ms")

            # Actual-size row labels; icons are pasted after the board is flattened.
            for s, sx in zip((16, 20, 24, 32), _actual_centres(center, (16, 20, 24, 32), 14)):
                b.text(sx, 544, str(s), "mono", 10.5, p["size_fill"], anchor="ms")

    out = b.finish()

    # Paste enlarged + actual-size icons crisp on top of the flattened board.
    for p in panels:
        px = p["x"]
        col_w = (panel_w - 60) / 3.0
        for i, (_, _, _) in enumerate(states):
            center = px + 30 + col_w * (i + 0.5)
            variant = ("tray-on", "tray-off", "tray-error")[i]
            zoomed = frames[(variant, 32)].resize((128, 128), Image.Resampling.NEAREST)
            _paste_icon(out, zoomed, center - 64, 256, "lt")
            for s, sx in zip((16, 20, 24, 32), _actual_centres(center, (16, 20, 24, 32), 14)):
                _paste_icon(out, frames[(variant, s)], sx, 506, "mm")

    # Footer ------------------------------------------------------------------
    b = ImageDraw.Draw(out)
    font = _font("semibold", 12)
    b.text((64, 648), "JustMute  ·  Tray icon set", font=font, fill="#7B889B", anchor="ls")
    font = _font("regular", 12)
    b.text((1296, 648), "Enlarged: 32 px frames ×4 nearest-neighbor   ·   Actual size: 16 / 20 / 24 / 32 px",
           font=font, fill="#6D7A8D", anchor="rs")
    return out


def _actual_centres(center_x: float, sizes: Sequence[int], gap: float) -> list[float]:
    total = sum(sizes) + gap * (len(sizes) - 1)
    x = center_x - total / 2.0
    out = []
    for s in sizes:
        out.append(x + s / 2.0)
        x += s + gap
    return out


# --------------------------------------------------------------------------
# App review sheet: hero 256, small-size pixel check, actual sizes on two bgs
# --------------------------------------------------------------------------
STRIP_SIZES = (16, 20, 24, 32, 40, 48, 64, 128)


def preview_app(frames: dict[tuple[str, int], Image.Image]) -> Image.Image:
    W, H = 1280, 930
    b = Board(W, H, "#111620", "#080B10", blobs=[
        (190, 240, 260, 230, MINT, 0.115),
        (900, 10, 430, 230, "#35527D", 0.085),
    ])

    # Header ------------------------------------------------------------------
    b.text(72, 72, "JUSTMUTE  /  APPLICATION ICON", "semibold", 12.5, MINT, tracking=2.4)

    # Wordmark + copy ----------------------------------------------------------
    x = 384
    wj = b.text(x, 164, "Just", "bold", 66, "#F5F7FA")
    b.text(x + wj, 164, "Mute", "bold", 66, MINT)
    b.text(x, 202, "Application icon system", "semibold", 20, "#C8D3E2")
    lines = [
        "A bold geometric microphone in mint on a deep-slate rounded tile,",
        "sliced by a coral mute slash. One composition, nine purpose-drawn",
        "frames — from a 16 px title-bar icon to the 256 px store view.",
    ]
    for i, line in enumerate(lines):
        b.text(x, 247 + i * 25, line, "regular", 15.5, "#93A0B4")

    # Palette chips -------------------------------------------------------------
    chip_x = x
    chip_y = 349
    specs = [
        ("Deep slate", "", SLATE_TOP, "square", SLATE_BOTTOM),
        ("Mint", "#5BE7A9", MINT, "dot", None),
        ("Coral", "#FF5D6C", CORAL, "dot", None),
    ]
    for name, val, col, kind, swatch_bottom in specs:
        w = _pill(b, chip_x, chip_y, 30, col, name, val,
                  fill="#141923", outline="#262F3E", label_fill="#E8EDF5", value_fill="#8E9BB0",
                  swatch_kind=kind, swatch_bottom=swatch_bottom)
        chip_x += w + 8

    # ICO frame chips ------------------------------------------------------------
    b.text(x, 404, "ICO FRAMES", "semibold", 10.5, "#708096", tracking=2.0)
    fx, fy = x, 438  # row centre
    for s in APP_SIZES:
        label = str(s)
        tw = b.width(label, "mono", 11.5)
        w = tw + 24
        b.rrect(fx, fy - 14, fx + w, fy + 14, 14, fill="#161C26", outline="#2A3444", width=1.2)
        b.text(fx + w / 2, fy + 4, label, "mono", 11.5, "#D8E0EC", anchor="ms")
        fx += w + 7
    b.text(fx + 2, fy + 4, "px", "semibold", 11.5, "#6F7D91")

    # Small-size pixel-check card -----------------------------------------------
    cx0, cy0, cx1, cy1 = 1036, 96, 1216, 326
    b.rrect(cx0, cy0, cx1, cy1, 18, fill="#121720", outline="#2A3443", width=1.4)
    ccx = (cx0 + cx1) / 2.0
    b.text(ccx, 126, "SMALL-SIZE CHECK", "semibold", 10, "#8492A6", anchor="ms", tracking=1.7)
    b.text(ccx, 292, "16 px frame · 8× nearest", "regular", 11.5, "#93A0B4", anchor="ms")
    b.text(ccx, 311, "Bolder cut, same silhouette", "regular", 11, "#6F7D91", anchor="ms")

    # Actual-size strips ----------------------------------------------------------
    strips = [
        dict(y=486, label="DARK TASKBAR", bg="#14171D", border="#28303D",
             strong="#EEF2F8", mid="#8E9BB0", dim="#768499", divider="#272F3D", hexcol="#F3F5F8"),
        dict(y=686, label="LIGHT TASKBAR", bg="#F3F5F8", border="#D9DFE8",
             strong="#182030", mid="#687589", dim="#7D8898", divider="#DDE3EB", hexcol="#14171D"),
    ]
    for st in strips:
        y0 = st["y"]
        b.rrect(64, y0, 1216, y0 + 188, 20, fill=st["bg"], outline=st["border"], width=1.5)
        b.text(96, y0 + 74, st["label"], "bold", 14, st["strong"], tracking=2.0)
        b.text(96, y0 + 99, "Actual-size frames", "regular", 12.5, st["mid"])
        b.text(96, y0 + 121, "16 → 128 px  ·  256 px above", "regular", 11.5, st["dim"])
        b.line(862, y0 + 30, 862, y0 + 158, st["divider"], 1.0)
        b.text(884, y0 + 74, "Drawn at every size", "semibold", 14, st["strong"])
        for i, line in enumerate((
            "Every frame is rendered from vector geometry",
            "at its target size and area-averaged — never",
            "scaled from a single 256 px bitmap.",
        )):
            b.text(884, y0 + 100 + i * 21, line, "regular", 12.5, st["mid"])

    # Footer ----------------------------------------------------------------------
    b.text(64, 908, "JustMute  ·  Application icon system", "semibold", 12, "#6E7B8E")
    b.text(1216, 908, "assets/preview/app-icon-preview.png  ·  generated by assets/tools/generate_icons.py",
           "mono", 10.5, "#5C697C", anchor="rs")

    out = b.finish()

    # Paste hero icon, pixel-check icon and all actual-size frames crisply.
    _paste_icon(out, frames[("app", 256)], 72, 100, "lt")
    zoom16 = frames[("app", 16)].resize((128, 128), Image.Resampling.NEAREST)
    _paste_icon(out, zoom16, ccx - 64, 140, "lt")

    d = ImageDraw.Draw(out)
    f_cap = _font("regular", 11.5)
    d.text((200, 382), "256 px frame · native render", font=f_cap, fill="#718096", anchor="ms")
    for st in strips:
        y0 = st["y"]
        row_x0, baseline, gap = 300, y0 + 146, 24
        x = row_x0
        for s in STRIP_SIZES:
            _paste_icon(out, frames[("app", s)], x + s / 2.0, baseline, "mb")
            f = _font("mono", 10.5)
            d.text((x + s / 2.0, y0 + 170), str(s), font=f, fill=st["dim"], anchor="ms")
            x += s + gap
    return out


# --------------------------------------------------------------------------
# Preview outputs & verification
# --------------------------------------------------------------------------
PREVIEW_FILES: dict[str, tuple[int, int]] = {
    "app-icon-256.png": (256, 256),
    "tray-on-32.png": (32, 32),
    "tray-off-32.png": (32, 32),
    "tray-error-32.png": (32, 32),
    "tray-preview.png": (1360, 684),
    "app-icon-preview.png": (1280, 930),
}
# Exact-size frame exports; must be byte-for-pixel identical to their ICO frame.
DIRECT_PREVIEWS: dict[str, tuple[str, int]] = {
    "app-icon-256.png": ("app", 256),
    "tray-on-32.png": ("tray-on", 32),
    "tray-off-32.png": ("tray-off", 32),
    "tray-error-32.png": ("tray-error", 32),
}
ICO_SPECS: tuple[tuple[str, str, tuple[int, ...]], ...] = (
    ("app", "app.ico", APP_SIZES),
    ("tray-on", "tray-on.ico", TRAY_SIZES),
    ("tray-off", "tray-off.ico", TRAY_SIZES),
    ("tray-error", "tray-error.ico", TRAY_SIZES),
)


def build_previews(frames: dict[tuple[str, int], Image.Image]) -> None:
    PREVIEW_DIR.mkdir(parents=True, exist_ok=True)
    for name, (variant, size) in DIRECT_PREVIEWS.items():
        frames[(variant, size)].save(PREVIEW_DIR / name, format="PNG", optimize=True)
    preview_tray(frames).save(PREVIEW_DIR / "tray-preview.png", format="PNG", optimize=True)
    preview_app(frames).save(PREVIEW_DIR / "app-icon-preview.png", format="PNG", optimize=True)


def verify_previews(frames: dict[tuple[str, int], Image.Image]) -> dict[str, dict]:
    """Check that every preview exists, is a PNG of the documented dimensions,
    and that the exact-size exports match their ICO frame pixel for pixel."""
    report: dict[str, dict] = {}
    for name, dims in PREVIEW_FILES.items():
        path = PREVIEW_DIR / name
        if not path.exists():
            raise AssertionError(f"missing preview: {name}")
        with Image.open(path) as im:
            if im.format != "PNG":
                raise AssertionError(f"{name}: expected PNG, got {im.format}")
            if im.size != dims:
                raise AssertionError(f"{name}: size {im.size} != expected {dims}")
            mode = im.mode
            rgba = np.asarray(im.convert("RGBA"), dtype=np.uint8)
        if name in DIRECT_PREVIEWS:
            variant, size = DIRECT_PREVIEWS[name]
            want = np.asarray(frames[(variant, size)].convert("RGBA"), dtype=np.uint8)
            if not np.array_equal(rgba, want):
                raise AssertionError(f"{name}: differs from the {size}px {variant} frame")
        report[name] = {"size": dims, "mode": mode, "bytes": path.stat().st_size}
    return report


# --------------------------------------------------------------------------
# Entry point
# --------------------------------------------------------------------------
def build_all(verbose: bool = True) -> dict[tuple[str, int], Image.Image]:
    frames: dict[tuple[str, int], Image.Image] = {}
    wanted = [("app", APP_SIZES), ("tray-on", TRAY_SIZES), ("tray-off", TRAY_SIZES), ("tray-error", TRAY_SIZES)]
    for variant, sizes in wanted:
        for size in sizes:
            frames[(variant, size)] = render_frame(variant, size)
            if verbose:
                print(f"  rendered {variant:10s} {size:3d}px")
    return frames


def write_all(frames: dict[tuple[str, int], Image.Image]) -> None:
    for variant, name, sizes in ICO_SPECS:
        write_ico(ASSETS_DIR / name, [(s, frames[(variant, s)]) for s in sizes])


def verify_all(frames: dict[tuple[str, int], Image.Image]) -> tuple[list[dict], dict[str, dict]]:
    reports = [verify_ico(ASSETS_DIR / name, sizes, frames) for _, name, sizes in ICO_SPECS]
    previews = verify_previews(frames)
    return reports, previews


def _print_report(reports: list[dict], previews: dict[str, dict], prefix: str = "") -> None:
    for r in reports:
        frames_txt = ", ".join(f"{f['size']} {f['encoding'].upper()}" for f in r["frames"])
        win = r["win32_load"]
        win_txt = f"Win32 LoadImage {sum(win.values())}/{len(win)} OK" if win else "Win32 load n/a"
        print(
            f"{prefix}OK {r['file']}: {r['bytes']} bytes | frames: {frames_txt} | "
            f"Pillow lists {len(r['pillow_sizes'])} sizes | {win_txt}"
        )
    for name, p in previews.items():
        print(f"{prefix}OK preview/{name}: {p['size'][0]}x{p['size'][1]} {p['mode']} {p['bytes']} bytes")


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--verify-only", action="store_true",
                        help="re-render in memory and verify existing ICO files + previews without writing")
    args = parser.parse_args(argv)

    if args.verify_only:
        frames = build_all(verbose=False)
        reports, previews = verify_all(frames)
        _print_report(reports, previews)
        print("Verification passed.")
        return 0

    print("Rendering frames ...")
    frames = build_all()
    write_all(frames)
    print("Building previews ...")
    build_previews(frames)
    print("Verifying ...")
    reports, previews = verify_all(frames)
    _print_report(reports, previews, prefix="  ")
    print("Done.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
