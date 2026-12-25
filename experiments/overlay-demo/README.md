# JustMute 悬浮徽章渲染原型（overlay-demo）

原生 Win32 离屏渲染的 JustMute 悬浮状态徽章：**Direct2D 1.0 + DirectWrite + WIC**，
输出 **32bpp 预乘 BGRA**，可直接喂给 `UpdateLayeredWindow`。当前渲染器支持三套主题
（曜夜 / 晴空 / 极光）与实时声量光环 / 背景填充。本目录同时提供三态与主题/声量 PNG
预览、合成效果图、自检、集成测试，以及一个可选的 `UpdateLayeredWindow` 真窗口 demo。

> 没有用 WebView / Electron / GDI+ / tiny-skia / ab_glyph。全部图形、中文文字、离屏表面
> 与像素读回都在 Win32 原生 API 内完成；唯一额外的运行时库是编码预览 PNG 用的 `png` crate
> （`render.rs` 本身不依赖它）。

---

## 1. 快速开始

工作目录：`C:\Users\Administrator\workspace\justmute\experiments\overlay-demo`

```powershell
cd experiments\overlay-demo

# 生成整套预览（默认写到 <本目录>\preview，与当前 cwd 无关）
cargo run --release -- --render-preview

# 88 项不变量自检（尺寸 / alpha / 预乘 / 颜色 / 脉冲 / hover / 主题 / 声量 / 圆角 / 填充裁切 / 确定性 / 性能）
cargo run --release -- --self-check

# 集成测试（10 个 + render.rs 内 5 个单测，共 15 passed）
cargo test --release

# 可选：真·分层窗口演示（左侧点击切换状态，右键关闭；--seconds 自动退出）
cargo run --release -- --window-demo --state muted --seconds 8
```

也可以从仓库根目录运行（`preview/` 仍写到 `experiments/overlay-demo/preview`）：

```powershell
cargo run --release --manifest-path experiments/overlay-demo/Cargo.toml -- --render-preview
```

当前环境已直接编译，产物在 `target\release\overlay-demo.exe`，也可以不经过 cargo 直接运行它。

其他入口：

```powershell
overlay-demo --render-one --state live --scale 1.5 --pulse 0.6 --hover --out path\to\one.png
overlay-demo --help
```

---

## 2. 预览产物（`preview/`）

全部由本次 `--render-preview` 实际生成；`muted/live/error.png` 为 **真实 RGBA 直通 alpha** PNG
（8-bit/通道，四通道，透明区域 alpha=0），不是白底截图。

| 文件 | 像素 | 内容 |
|---|---|---|
| **`muted.png`** | 440×136 | **必交** Muted，`scale=2.0`, `pulse=0`, `hover=false`，RGBA 直通 alpha |
| **`live.png`** | 440×136 | **必交** Live，同上 |
| **`error.png`** | 440×136 | **必交** Error，同上 |
| `1x-muted.png` / `1x-live.png` / `1x-error.png` | 220×68 | 100% DPI 真实尺寸（`scale=1.0`），同一渲染器直接输出 |
| `composited-muted.png` 等 3 张 | 640×200 | 浅色"桌面"合成图：2× 徽章 + 真实透明合成，便于看柔和阴影、94% 半透与描边 |
| `showcase.png` | 960×540 | 三态评审总览：每行 Muted / Live / Error；左列深色背景、右列浅色背景（均为 2×） |
| `variants.png` | 960×644 | 动效评审：第 1 行 Muted pulse 0 / 0.55；第 2 行 Muted pulse 1.0 / hover；第 3 行 Live pulse 0 / 0.55；第 4 行 Error pulse 0 / hover（全部 2×，深色底） |
| `scales.png` | 1460×200 | DPI 评审：Muted 以 1.0×、1.25×、1.5×、2.0× 并排放在深色底上（保持各自真实像素尺寸） |
| `themes-dark.png` / `themes-light.png` | 1440×540 | 三主题 × 三态（列：曜夜 / 晴空 / 极光；行：Muted / Live / Error），分别置于深/浅底，2× |
| `levels-dark.png` / `levels-light.png` | 2400×540 | 声量 0 / .25 / .5 / .75 / 1.0 × 三主题（Live，`both` 模式），深/浅底，2× |
| `level-modes-dark.png` / `level-modes-light.png` | 1920×360 | level=0.65 时 Off / Halo / Fill / Both 四模式 × 晴空/极光，深/浅底，2× |
| `radii-dark.png` / `radii-light.png` | 2400×540 | 圆角 0 / 6 / 12 / 22 / 25 DIP × 三主题（Live，level .55，Both），深/浅底，2× |

> 需求要求的 `muted.png` / `live.png` / `error.png` 选择 **2×（440×136）** 是为了评审时中文更清晰；
> 规格明确允许"scale=1.0 或更高"。100% DPI 的真实 1× 效果看 `1x-*.png`（220×68）。
> 实际 ULW 位图由 `render()` 直接给出，不依赖 PNG 缩放。

直接用 Pillow 核验（结果见 §6）：`mode=RGBA`、`alpha` 范围 0..255、四个角与最外圈均为 0、
内部采样 `RGBA=(20, 23, 29, 240)` 即 `#14171D` @ 94.1%。

---

## 3. 视觉规格与实现对照

所有尺寸/坐标均为 **逻辑像素（DIP，96 DPI 下的 px）**；DPI 缩放由 Direct2D 整体完成。

| 规格项 | 实现 |
|---|---|
| 画布 / 安全边 | 220×68 逻辑画布；主体药丸 `x=8..212, y=7..57`（204×50，默认圆角半径 22，可调 0–25 DIP）；外圈留 ~8 px 给阴影，最外一圈像素 alpha 恒为 0 |
| 底色 | `#14171D` @ alpha 0.94（D2D 里 `a=0.94`）。实测内部 PNG：`RGBA=(20,23,29,240)`，100% 命中 |
| 玻璃高光 | 主体顶部白色线性渐变 alpha 0.062 → 0（在主体高度 72% 处归零），只在药丸内，增加层次而不改变底色观感 |
| 描边 | 1 DIP、白色 alpha 0.12，内缩 0.5 DIP 画在药丸内沿（1× 为清晰 1 px 线，2× 为 2 px）；`hover` 提到 0.20；pulse 时混入状态色并提亮 |
| 阴影 | 纯黑、下偏 2.5、峰值 alpha 0.40；见 §4 的解析式软阴影（上升余弦衰减半径 7.5；hover 峰值 0.46） |
| 左侧图标 | 30–31 px 高（ink y≈16..47）麦克风：胶囊话筒（半填充：accent 16% + 2.0 DIP 线性描边）+ 10 半径 U 形托架 + 竖杆 + 圆角底座；全部 accent 色 |
| Muted | `#FF5D6C`；从底部左到顶部右的斜杠（先画 5.6 DIP 的药丸底色"挖空"描边，再画 2.4 DIP 强调色斜杠，形成干净留白缺口）；标题「已静音」/ 副标题「可以放心交谈」 |
| Live | `#5BE7A9`；右侧两条声波弧（半径 14.2 / 18.2，±33°，1.8 DIP 圆头）；标题「麦克风开启」/ 副标题「正在使用麦克风」 |
| Error | `#FFB454`；右下角小圆形警示徽章（r=6.2，带药丸底色隔离环）+ 深色「!」；标题「麦克风不可用」/ 副标题「请检查输入设备」 |
| 标题 | `Microsoft YaHei UI`，16 DIP，DirectWrite 字重 `SEMI_BOLD(600)`（本机 YaHei UI 只有 Regular/Bold/Light，命中 Bold），颜色 = 白 `#F9FAFC` 混入 9% 状态色（如 Muted≈`#FAECEF`） |
| 副标题 | 同字体，11 DIP，`NORMAL(400)`，纯白 alpha 0.56；位于标题下方，与标题左对齐 |
| 布局 | 图标中心 (42, 31.8)；文字起点 x=75.5；标题 layout top=12.4、副标题 layout top=36.0。像素实测：标题 ink y=16.0..31.5、副标题 ink y=38.5..49.0；Error 最长标题右端 x=170.0，距药丸右边 42 px |
| 右侧 | 无任何控件/附加元素；右侧留白是构图的一部分 |
| 三态预览 | `scale=2.0`，`pulse=0`，`hover=false`（另有 1× 版本） |

**悬浮状态色**：`Muted=#FF5D6C`、`Live=#5BE7A9`、`Error=#FFB454`、`BG=#14171D`。

### 动效参数语义

`pulse ∈ [0, 1]` 是**高亮强度**（越界钳制，NaN 视为 0；`pulse=0` 时不绘制任何额外像素，
与 `hover=false` 的静止帧逐字节一致）：

- 图标组中心（含声波 / 警示徽章的整体视觉中心）画扩散环：半径 `18.0 + 4.5*pulse`，
  线宽 1.5 DIP，accent alpha `0.58 * pulse * (1 - 0.30 * pulse)`，始终在药丸内部；
- 图标后方的 accent 径向光晕强度 `0.10 + 0.30*pulse`（hover 再 +0.05，封顶 0.48）；
- 描边混入 accent `30%*pulse`，alpha `+0.18*pulse`（封顶 0.42）；胶囊半填充 `+0.10*pulse`。

推荐用法（`window_demo` 即如此实现）：

- **状态切换 ping**：`t∈[0,1]` 上取 `pulse = sin(π·t)`，动画时长约 0.55 s → 0→1→0 一次脉冲；
- **呼吸光环**：在 0↔1 间缓慢往复；`pulse=0` 即完全静止。

`hover`（布尔）是克制的整体提亮：底色向白混 4.5%（约 `#1F2127`）且 alpha 0.95、描边 0.12→0.20、
顶部高光 +0.020、阴影峰值 0.40→0.46、图标光晕 +0.05、胶囊填充 +0.04。文字不变。

---

## 4. 渲染管线与 DPI 缩放

```
BadgeRenderer::render(state, scale, pulse, hover)
  ├─ IWICImagingFactory::CreateBitmap(width=round(220·scale), height=round(68·scale),
  │                                  GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
  ├─ D2D1Factory::CreateWicBitmapRenderTarget(&wicBitmap,
  │        D2D1_RENDER_TARGET_PROPERTIES {
  │            pixelFormat = { DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED },
  │            dpiX = dpiY = 96·scale, usage = NONE, minLevel = DEFAULT })
  ├─ rt.BeginDraw(); rt.Clear(transparent); SetAntialiasMode(PER_PRIMITIVE);
  │  SetTextAntialiasMode(GRAYSCALE)          // 关键：不能用 ClearType
  │  绘制顺序：药丸填充 → 顶部玻璃高光 → 图标光晕 → 脉冲环 → 图标 → 标题/副标题 → 1 DIP 描边
  ├─ rt.EndDraw(None, None)
  ├─ IWICBitmap::Lock(WICBitmapLockWrite) → GetStride/GetDataPointer → 逐行拷贝为紧凑 BGRA
  └─ CPU 合成解析式软阴影 → RenderResult { width, height, bgra_premultiplied, ... }
```

**DPI 缩放方式（重点）**

1. 位图**像素**尺寸 = `round(220·scale) × round(68·scale)`（1.0/1.25/1.5/2.0 分别为
   220×68 / 275×85 / 330×102 / 440×136，全部整除无半像素）。
2. Render target 的 **DPI = 96·scale**，于是它的逻辑坐标系统终是 **220×68 DIP**：
   绘制代码里的所有坐标/字号/描边宽度都按 DIP 写死，**不做任何手动乘 scale**；
   Direct2D 自动把几何、文字和 1 DIP 描边栅格化到目标像素（2× 时描边自动变 2 物理像素）。
3. 阴影在 CPU 后处理中把像素中心映射回逻辑坐标（`sx = width/220`, `sy = height/68`），
   因此 1.25/1.5 等非整数倍率下阴影范围和 `alpha=0` 边界仍严格一致。
4. 支持的 `scale` 范围是 `[1.0, 4.0]`；范围外/非有限值返回 `RenderError { stage: "scale" }`，
   避免小于 1× 时安全边被压扁或超尺寸时意外吃内存。实测 1.0 / 1.25 / 1.5 / 2.0 全部通过。

**软阴影（解析式，无额外依赖）**

D2D 1.0 的 WIC render target 没有 Gaussian blur effect（那需要 `ID2D1DeviceContext` + effects），
所以药丸+文字由 D2D 原生绘制后，在同一张预乘 BGRA 缓冲上做一次 CPU 合成：

- 形状：主体药丸向下偏移 `dy=2.5` 的圆角矩形，圆角矩形 SDF `d_shadow`；
- 衰减：`d_shadow≤0` 为 1，否则 `0.5·(1+cos(π·d/7.5))`，在逻辑半径 7.5 处精确归零；
- 主体下方淡出：用**未偏移药丸的 SDF** `d_pill` 做 `smoothstep(-0.9, 0.25, d_pill)` 遮罩，
  使药丸内部恢复为规定 94% alpha（而非 96.5%），同时药丸下沿外侧 0–2.5 px 处阴影已是满强度，
  没有亮缝（见 §8 踩坑 #4）；
- 合成（阴影纯黑，所以预乘 RGB 不变，只加 alpha）：`a' = a + s·(1−a)`；
- 最外圈像素 alpha 实测恒为 0（四个目标 scale 均如此，见 `--self-check`）。

**中文排版**：`DWriteCreateFactory(SHARED)` → `GetSystemFontCollection` + `FindFamilyName`
确认 `Microsoft YaHei UI` 存在，否则回退 `Microsoft YaHei`，再退 `Segoe UI`；用
`CreateTextLayout` 预生成三态标题/副标题 layout 并缓存；`DrawTextLayout` 绘制。
`SetLineSpacing(UNIFORM, title=22/baseline 17, subtitle=16/baseline 12)` 固定垂直节奏，
再用像素实测微调 `TITLE_Y / SUBTITLE_Y`。文本抗锯齿强制 `D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`。

---

## 5. 可复用渲染模块 API（`src/render.rs`）

`src/render.rs` 是**单文件、可整文件复制**到主工程 `src/render.rs` 的模块；不依赖
`png`、`preview.rs`、`main.rs`、`window_demo.rs`，也不做任何磁盘/控制台副作用。

### 5.1 主工程依赖

```toml
[dependencies]
windows = { version = "=0.62.2", features = [
    "Win32_Foundation",
    "Win32_Graphics_Direct2D",
    "Win32_Graphics_Direct2D_Common",
    "Win32_Graphics_DirectWrite",
    "Win32_Graphics_Dxgi_Common",
    "Win32_Graphics_Imaging",
    "Win32_System_Com",
] }
windows-numerics = "0.3.1"
```

（上述 7 个 windows feature 就是 `render.rs` 的全部需求。本 demo 为了 `--window-demo`
多开了 `Win32_Graphics_Gdi`、`Win32_System_LibraryLoader`、`Win32_UI_WindowsAndMessaging`、
`Win32_UI_HiDpi`；`png = "0.18.1"` 只用于预览编码，主工程不需要。）

### 5.2 接口

```rust
use overlay_demo::render::{
    BadgeRenderer, BadgeState, LevelVisualization, OverlayTheme,
};

let renderer = BadgeRenderer::new()?;               // 在 UI 线程创建一次
// 原版 + 零电平的兼容入口：
let out = renderer.render(BadgeState::Muted, 2.0, 0.0, false)?;
// 可选主题 + 实时声量（level 0..=1；level_style 决定光环/填充/两者/关闭）：
let out = renderer.render_scene(
    BadgeState::Live, 2.0, 0.0, false,
    OverlayTheme::Daylight, 12.0, 0.65, LevelVisualization::Both,
)?;

// out.width, out.height
// out.bgra_premultiplied: Vec<u8> — BGRA 预乘, top-down, 无行填充, 长度 = w*h*4
// 额外元数据: out.state, out.scale, out.pulse, out.hover, out.theme, out.corner_radius, out.level, out.level_style
// out.pixel(x, y) -> Option<[B, G, R, A]>
```

- `BadgeRenderer::new() -> Result<BadgeRenderer, RenderError>`：内部 `CoInitializeEx(STA)`
  （若线程已是其它 COM apartment 则沿用，不报错；自己成功初始化的部分在 `Drop` 中
  `CoUninitialize`）；创建 D2D/DWrite/WIC factory、圆角描边样式、三段路径几何、三态文字 layout。
- `render(&self, state: BadgeState, scale: f32, pulse: f32, hover: bool)
  -> Result<RenderResult, RenderError>`：纯函数式（`&self`，可反复调用，输出确定、逐字节可复现）。
- `render_scene(&self, state, scale, pulse, hover, theme: OverlayTheme,
  corner_radius: f32, level: f32, level_style: LevelVisualization)
  -> Result<RenderResult, RenderError>`：主题、圆角与声量主入口。
  `OverlayTheme::{Midnight, Daylight, Aurora}` 的默认半径 `body_radius()` 分别为
  22 / 12 / 12 DIP，`default_corner_radius()` 给出对应整数；`corner_radius` 会钳制到
  `MIN_CORNER_RADIUS..=MAX_CORNER_RADIUS`（0..=25 DIP），NaN 回退主题默认。
  `LevelVisualization::{Off, Halo, Fill, Both}`；`Off` 与 `level=0` 输出逐字节相同。
  旧 `render()` 等价于 `Midnight + 22 DIP + level 0 + Both`。
- `BadgeState::{Muted, Live, Error}`；`ALL`、`key()`、`from_key()`、`title()`、`subtitle()`、
  `accent()`（颜色 RGB `[u8;3]`）。
- 公开常量：`LOGICAL_WIDTH=220.0`、`LOGICAL_HEIGHT=68.0`、`BASE_DPI=96.0`、
  `MIN_SCALE=1.0`、`MAX_SCALE=4.0`、`MIN_CORNER_RADIUS=0.0`、`MAX_CORNER_RADIUS=25.0`、
  `COLOR_BG`、`COLOR_MUTED`、`COLOR_LIVE`、`COLOR_ERROR`。
- `RenderError`：`Display` 含 stage + HRESULT；`stage()` / `hresult()`。
- `font_family()`：返回实际命中的中文字体族名（本机实测 `Microsoft YaHei UI`）。
- **线程**：`BadgeRenderer` 持有单线程 D2D factory 与 COM 对象；**在哪个线程创建就在哪个线程
  调用 `render`**（通常就是拥有隐藏 overlay 窗口的 UI 线程）。不要跨线程共享。
- **内存/性能**：每次 `render` 重新创建 WIC 位图 + 目标 + 少量 brush；2×（440×136）实测
  **约 1.0–1.3 ms/帧**（12 逻辑核机器，release，30 次平均）。对于 60 fps 脉冲动画
  只占约 6–8% 单核；建议按需渲染（仅 state / hover / pulse 帧变化 / DPI 变化时）。

### 5.2.1 主题与声量规格

- `OverlayTheme::Midnight`（曜夜，原版）：`body_radius=22`、底色 `#14171D`@94%、薄荷绿
  `#5BE7A9` / 珊瑚红 `#FF5D6C` / 琥珀 `#FFB454`；`level=0` 时保持上一版的几何与色彩。
- `OverlayTheme::Daylight`（晴空）：`body_radius=12`；冰白 `#FBFDFF`→浅蓝 `#E4F1FF`
  纵向渐变 @96%；深色标题 `#0F2337`、副标题 `#4A5F76`；强调色青绿 `#08A68C` / 珊瑚红
  `#F04B5A` / 琥珀 `#DD830D`；冷色描边 `#A4C6E4` 与更轻的阴影（alpha 0.30）。
- `OverlayTheme::Aurora`（极光）：`body_radius=12`；清亮蓝 `#16537A`→深海蓝
  `#0B253F` 渐变 @94%；强调色薄荷青 `#57F2C4` / 亮粉 `#FF6F8E` / 金色 `#FFD166`；
  浅蓝描边 `#A8E3FF` 与更强的光晕（alpha 最高 0.74）。
- **声量填充 `Fill`**：内缩 2 DIP 的强调色圆角条，宽度 `(BODY.w-4)·level`，从左向右
  渐变（alpha 随 level 提升）；自身圆角为 `min(max(corner_radius-2,0), fill_w/2, fill_h/2)`。
  整个填充由 `ID2D1RoundedRectangleGeometry` 药丸外轮廓的图层几何蒙版裁切，所以窄填充
  （右端半径被 `fill_w/2` 限制）或自定义小/大圆角时，左端弧线与右端圆帽都不会探出外框。
- **声量光环 `Halo`**：以图标组为中心，半径 `20.2+3.8·level`、线宽 `1.2+1.2·level`、
  alpha `halo_alpha·level^0.75`；同时径向光晕强度加 `glow_level·level`，图标颜色按
  `icon_whiten_level·level` 向白提亮。光环完全在药丸主体内。
- **平滑由使用方负责**：`render_scene` 只消费 0..=1 的平滑电平；正式版的 `Overlay::set_level`
  做 28 ms / 140 ms 包络。`level > 0` 但模式为 `Off` 时会忽略（结果同零电平）。

### 5.3 模块内部结构（复制后想改视觉时）

- 顶部常量：`BODY`（药丸 rect + 半径）、`ICON_CX/ICON_CY`、`TEXT_X/TITLE_Y/SUBTITLE_Y`、
  字体尺寸、`SHADOW_*`。改布局/字号/阴影只需动这里。
- `BadgeState` 的 `title()/subtitle()/accent()/focus()`：改文案/颜色/图标光晕中心。
- `draw()`：绘制顺序及 hover/pulse 公式（`glow_strength`、`ring_radius`、`border_alpha` 等）。
- `build_cradle()/build_wave()`：图标路径；`BadgeRenderer::draw` 里的 `match state` 画
  Muted 斜杠、Live 声波、Error 警示徽章。
- `composite_shadow()`：软阴影；`read_back()`：WIC 读回；`to_rgba_straight()` 在
  `preview.rs`（不要把它放进 `render.rs`，ULW 要预乘）。

本 demo 的 `preview.rs`、`main.rs`、`window_demo.rs`、`tests/` 都不需要复制。

---

## 6. 集成 `UpdateLayeredWindow`（已在 `--window-demo` 实测）

完整可运行代码见 [`src/window_demo.rs`](src/window_demo.rs)（约 400 行，含注释）；
核心步骤与要点：

1. **进程/窗口 DPI 感知**：创建窗口前 `SetProcessDpiAwarenessContext(
   DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`。`GetDpiForWindow(hwnd) / 96.0` 就是 `scale`
   （本机 125% → 120 → 1.25）。
2. **窗口样式**：`WS_POPUP` + `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
   （无任务栏按钮、不进 Alt-Tab、点击不抢焦点）。先不 `WS_VISIBLE`。
3. **Top-down 32bpp DIB**：
   ```rust
   BITMAPINFOHEADER { biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32,
                      biCompression: BI_RGB.0, biSizeImage: 0, .. }
   CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
   SelectObject(mem_dc, HGDIOBJ(dib.0))
   ```
   负的 `biHeight` 使 DIB 行序为 top-down，与 `RenderResult.bgra_premultiplied` 完全一致：
   **直接 `memcpy`**（无行距转换）。
4. **每帧/每次变化**：
   ```rust
   let frame = renderer.render(state, scale, pulse, hover)?;
   ptr::copy_nonoverlapping(frame.bgra_premultiplied.as_ptr(), dib_bits, len);
   let blend = BLENDFUNCTION {
       BlendOp: AC_SRC_OVER as u8, BlendFlags: 0,
       SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8,
   };
   UpdateLayeredWindow(hwnd, None, Some(&pt_dst), Some(&size),
       Some(mem_dc), Some(&pt_src /* 0,0 */), COLORREF(0), Some(&blend), ULW_ALPHA)?;
   ```
   `pt_dst` 是屏幕物理像素位置；`size` 是 `(width, height)` 物理像素；`ULW_ALPHA` 要求
   源位图为 **预乘 BGRA** 且 `AlphaFormat = AC_SRC_ALPHA` —— `RenderResult` 正好就是这个格式。
   第一次成功 `UpdateLayeredWindow` 后再 `ShowWindow(hwnd, SW_SHOWNOACTIVATE)`，无空白闪烁、
   不抢焦点。ULW 接管内容后不需要在 `WM_PAINT` 里绘制（也不需要 `BeginPaint`）。
5. **动效驱动**：自建 ~15 ms 定时器（demo 用 `PeekMessage` 轮询 + `sleep(15ms)`）或
   `SetTimer`/`CreateTimerQueueTimer`；只在 dirty 时（state / hover / pulse 帧值 / DPI 变化）
   重新 `render` + ULW。demo 在点击切换时执行 `pulse = sin(π·t)`，`PULSE_SECS=0.55`。
6. **DPI 变化**：监听 `WM_DPICHANGED`（或像 demo 那样轮询 `GetDpiForWindow`）→ 重新计算
   `scale`、`w/h`、重建 DIB、重定位、重绘。多显示器请用 `MonitorFromWindow` +
   `GetMonitorInfoW` 的 work area 计算 `pt_dst`（demo 为了最小化只用主屏
   `GetSystemMetrics(SM_CXSCREEN/SM_CYSCREEN)` 底部居中）。
7. **命中区域**：分层窗口仍是矩形窗口，透明安全边（约 8 逻辑 px 及圆角外侧）也会收到
   鼠标消息。正式版请在 `WM_LBUTTONUP` 中把屏幕点换算到逻辑坐标并检查是否落在
   `x∈[8,212], y∈[7,57]` 的药丸内，或在 `WM_NCHITTEST` 对药丸外返回 `HTTRANSPARENT`。
   demo 简化处理为整个矩形区域（点击左键 = 循环 Muted→Live→Error，右键 = 关闭），
   并用 `GetCursorPos` + `GetWindowRect` 轮询 hover。
8. **清理**：`SelectObject(mem_dc, old)` → `DeleteObject(HGDIOBJ(dib.0))` → `DeleteDC(mem_dc)`；
   `DestroyWindow` + `UnregisterClassW`。demo 的 `DibSurface::drop` 已处理。

> **不要混淆两种 alpha**：ULW 要预乘 BGRA（`RenderResult.bgra_premultiplied` 原样用）；
> PNG 要直通 RGBA（`preview::to_rgba_straight` 仅用于导出）。把直通 RGBA 喂给 ULW 会让
> 半透明边缘和阴影发黑、变亮；把预乘喂给 PNG 会得到偏暗的暗边。

**真窗口实测（本机为 2560×1440 @ 125% 缩放）**：

- 日志：`dpi=120 scale=1.25 layer=275x85 at (1142,1205)` → 分层窗口按物理像素 275×85 正确显示，
  屏幕截图确认中文、图标、半透药丸与阴影都正常，背景可透出；窗口不抢焦点。
- 通过向窗口 `PostMessageW(hwnd, WM_LBUTTONUP, 0, 0)` 模拟左键：日志 `click -> live`，
  随后呈现 36 帧（初始静止帧 + 0.55 s 脉冲逐帧 + 最终静止帧）并回到静止画面；截图确认
  薄荷色扩散环/光晕确实出现在真实 ULW 窗口里。`--seconds` 到时自动退出。
- 说明：真实鼠标 hover 未在窗口 demo 中人工验证（预览 `variants.png` 与 `--self-check`
  已覆盖渲染路径；窗口侧 hover 只是 `GetCursorPos` 命中矩形后把 `hover=true` 传给 `render`）。
- 上面"桌面实拍"只保存在 `target/inspect/` 作为内部核对，未放入 `preview/`（避免把无关桌面
  内容带入交付）；`preview/` 全部是程序生成的干净图。

---

## 7. 验证与实测结果

### 7.1 `--self-check`（88 PASS / 0 FAIL）

覆盖：三态 × 四档 scale 的 12 组 —— 尺寸 + buffer 长度、预乘不变式（B,G,R ≤ A）、
最外圈 alpha=0、药丸内部 alpha/颜色采样；三态 accent 墨迹像素数；pulse=1 / hover 确实改变输出；
两次渲染逐字节相同；pulse 负值钳制到 0 后与基线一致；scale 0.5 与 9.0 被拒绝。
新增：三主题 × 三态（2×）的尺寸/预乘/安全边；每主题 `Off` 与静音基线逐字节相同、
level 0.9 改变画面、Halo/Fill/Both 互不相同、level 0.25→1.0 填充区平均 alpha 增长；
圆角 0/6/12/22/25 的元数据/可见差异/越界钳制/NaN 回退；3 主题 × 5 半径 × 4 音量共
60 组填充外轮廓检查（外框外逐像素等于无填充基线、框内确有填充变化）。
另有 5 项模块内单测（含主题目录/默认半径/亮度断言、模式语义与既有渲染辅助）。
末尾打印 2× 平均帧时间：**约 1.0–1.3 ms/帧**（加入裁切层后本次实测 1.04 ms）。

### 7.2 集成测试 `cargo test --release`

`5 passed`（`render.rs` 内单测：状态元数据、SDF 符号、阴影安全边、主题目录/默认圆角、声量模式）+ `10 passed`
（`tests/render_invariants.rs`：中文字体解析、四档 DPI 尺寸与透明最外圈、预乘不变式、
`#14171D`@94.1% 内部采样（含 PNG 直通值）、三态 accent、文字墨迹不越界且副标题可见、
pulse/hover/确定性/钳制、直通 alpha 往返误差 ≤1 LSB、非法 scale 拒绝、状态文案对照）。

### 7.3 PNG 像素核验（Pillow 12.3，独立于生成代码）

| 检查 | `muted.png` / `live.png` / `error.png`（2×） | `1x-*.png` |
|---|---|---|
| PNG mode / size | RGBA / 440×136 | RGBA / 220×68 |
| alpha 范围 | 0..255 | 0..255 |
| 完全透明像素占比 | 11.4%（6820 px） | 10.3%（1538 px） |
| 最外圈 alpha 最大值 | 0 | 0 |
| 非零 alpha 包围盒 | (2,5)..(437,132) | (1,2)..(218,66) |
| 内部逻辑 (193,44) 像素 | RGBA = (20,23,29,240) → `#14171D` @ 94.1% | 相同 |

（2× 的非零包围盒进入安全边是阴影的柔和尾部；最外圈仍精确为 0；1× 时阴影在 x=1..218、y=2..66
内淡出。逻辑 y=44 在两处都低于玻璃高光区，因此是纯底色。）

### 7.4 预览生成耗时

`--render-preview` 一次生成 12 个文件（3 张 2× 三态 + 3 张 1× + 3 张合成 + 3 张评审拼图）
含进程启动约 **0.30–0.35 s**。首次完整 cargo 构建（windows 0.62.2 等）约 1 分钟级。

---

## 8. 踩过的坑与解决

1. **windows 0.62.2 绑定路径与旧版不同**
   - `BOOL` / `HRESULT` 在 `windows::core`，不在 `Win32::Foundation`；
   - `DrawText` / `CreateTextLayout` 接收 `&[u16]`（UTF-16 slice）而不是 `PCWSTR`；
   - `ID2D1GeometrySink` 的 `BeginFigure/EndFigure/Close` 来自其基接口
     `Common::ID2D1SimplifiedGeometrySink`（经 `Deref` 可用，必须 `use` Common）；
   - `CreateWicBitmapRenderTarget` 同时需要 `Win32_Graphics_Direct2D_Common` +
     `Win32_Graphics_Dxgi_Common` + `Win32_Graphics_Imaging`，缺一个方法就不生成；
   - 直接使用 `windows_numerics::Vector2` 需要单独依赖 `windows-numerics = "0.3.1"`
     （`windows` 不会 re-export 它）。
2. **D2D 画到透明 WIC 位图的 alpha 模式**：必须显式
   `D2D1_PIXEL_FORMAT { format: B8G8R8A8_UNORM, alphaMode: PREMULTIPLIED }` +
   `GUID_WICPixelFormat32bppPBGRA`，`Clear` 用全 0；否则 alpha 可能被当忽略。
3. **透明层上的中文文本必须 grayscale 抗锯齿**：D2D 在 WIC 目标上默认的文本 AA 并不保证是
   grayscale；显式 `SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE)`。若走 ClearType，
   亚像素 RGB 彩边会进入 alpha 位图，在任意壁纸上都会出现彩边/脏边。实测 grayscale 下
   标题与 11 px 副标题均清晰可读。
4. **软阴影底部的 1.4 px 亮缝（已修）**：第一版用**偏移后阴影形状**的 SDF 同时做
   "药丸下方淡出"，但阴影下偏 2.5 px，于是淡出区落在药丸下沿之外的 y∈[57,58.6]，
   紧贴药丸下边缘出现了两行 alpha=0 的空档，浅色背景上可见"阴影和药丸脱开"。
   修复：衰减仍用阴影形状 SDF（`d_shadow`，下偏 2.5），但"药丸下方淡出"改用**原药丸**
   SDF（`d_pill`）的 `smoothstep(-0.9, 0.25, d_pill)`。修复后底部自 y=57 起阴影即 102/255
   并连续下降；药丸内部仍为 240/255（94.1%），侧边/顶边观感不变。逐像素 profile 核对见
   §7.3 与 `composite_shadow` 单元测试。
5. **`#14171D` 到底是 94% 还是 96%？** 若让阴影完整叠在 94% 药丸下面，合成后内部 alpha 会
   变成 `1−(1−0.94)(1−0.40)=96.4%`，与规格"约 94%"有出入；上面第 4 条的 `d_pill` 淡出遮罩
   同时把内部 alpha 精确保持到 **240/255 = 94.1%**，而阴影在药丸外沿仍是满强度。
6. **透明安全边**：用 `sx=width/220, sy=height/68` 把像素中心映射回逻辑坐标（而不是
   `1/scale`），这样即便位图尺寸经过 `round()`，最外圈像素中心距阴影形体仍 ≥ 半径 7.5，
   保证所有 scale 下最外圈 alpha 严格 0；测试里对 1.0/1.25/1.5/2.0 全量扫描。
7. **预乘 vs 直通**：WIC PBGRA/D2D 输出是预乘 BGRA；PNG 需要直通 RGBA。直通转换
   `round(pm*255/a)`（a=0 则 (0,0,0,0)）；往返误差 ≤1 LSB 有测试。ULW 则必须保留预乘原样。
   最初 PNG 若直接当 BGRA 用会红蓝互换，若当直通则出现暗边——两条路径要分清。
8. **中文 semibold 字重**：`Microsoft YaHei UI` 在本机只装了 Regular / Bold / Light，
   DWrite 对 `SEMI_BOLD(600)` 的实际匹配是 Bold（700）；标题观感是稳重的 semibold/bold 区间，
   清晰但不纤细。若想更轻可把 `DWRITE_FONT_WEIGHT_SEMI_BOLD` 改成 `NORMAL`（会明显变细），
   不建议为了字重引入第三方字体（增加包体、且中文 hinting 不如系统 YaHei）。
   另外用 `SetLineSpacing(UNIFORM, …)` 才把两行字的 ink 稳定在 y=16..31.5 / 38.5..49。
9. **图标不要依赖 D2D arc 的 sweep 方向**：`D2D1_SWEEP_DIRECTION_*` 在屏幕坐标系里容易记反，
   stroke 也易走样。改成显式三次 Bézier：托架半圆用 κ=0.5523，声波弧用 `k=4/3·tan(Δ/4)·r`；
   位置精确且跨 DPI 一致。静音斜杠先用 5.6 DIP 的**药丸底色不透明描边**"挖空"，再叠 2.4 DIP
   accent 斜杠，hover 时挖空色同步用 hover 底色（否则 hover 下会看到底层原底色透出/色差）。
   斜杠挖空是圆头，所以两端会形成暗色圆帽，这是有意的负形留白，不是描边错误。
10. **边框对齐**：1 DIP 描边内缩 0.5 DIP（`x+0.5..right−0.5`, `r−0.5`）画在药丸内沿，
    1× 时直边（x=8/212, y=7/57）落在整像素，不出现半像素模糊；圆角交给 D2D AA。
    顶部玻璃高光只叠在药丸内（`FillRoundedRectangle` 自带圆角裁切），不需要 layer/clip。
11. **WIC 读回**：`IWICBitmap::Lock` 的 flags 是裸 `u32`（`WICBitmapLockWrite.0 as u32`），
    不是 `WICBitmapLockFlags` 新类型；`GetDataPointer` 是 out 参数；**stride 必须自己处理**
    （虽然 PBGRA 通常紧凑，本实现仍按 stride 逐行拷贝）；`IWICBitmapLock` 要在拷贝完再释放。
    使用 `WICBitmapCacheOnLoad`，不要 `NoCache`（渲染目标回读更稳妥）。
12. **`UpdateLayeredWindow` 的 DIB / 显示细节**：负 `biHeight` 才是 top-down（否则上下颠倒）；
    `UpdateLayeredWindow` 调用前后要 `SelectObject` 好 DIB；首次显示放在首次 ULW 成功后用
    `SW_SHOWNOACTIVATE`，避免空白窗口闪现或抢焦点；`WS_EX_NOACTIVATE` 下窗口不会拿键盘焦点，
    所以 demo 用右键/超时退出而不是依赖 Esc；`WM_PAINT` 不参与。
13. **PowerShell 里 `cargo` 的 stderr（Compiling/Finished）会被当成 NativeCommandError**，
    看到 `[exit code: 1]` 时以是否打印 `Finished` / 实际 exe 为准；`$LASTEXITCODE` 在
    `Select-Object -First` 提前截断管道时会变成 -1，跑完整输出或直接调用 exe 更可靠。
14. **依赖下载**：`windows 0.62.2` 使用本地 cargo 缓存；`png 0.18.1` 的少量配套 crate
    （crc32fast 1.5.6、flate2 1.1.11、zlib-rs 0.6.10 等）是这次解析下载的，已锁在
    `Cargo.lock`。主工程若只复制 `render.rs` 不需要 `png` 及其依赖。

---

## 9. 设计取舍与已知限制

- **为什么不做 1:1 像素手绘 / tiny-skia**：原生 D2D + DirectWrite 在本机一次通过，中文排版、
  字重匹配、系统字体 hinting 与抗锯齿最贴近主程序 UI；tiny-skia/ab_glyph 需要自己解决
  CJK shaping、字体查找与 DPI hinting，收益不大。GDI+ 则中文渲染和描边控制更弱。
- **左侧固定起点、右侧留白**：三态共享同一布局起点，状态切换时图标和文字不会左右跳动；
  代价是 Muted 右侧留白较大（约 60 px）、Error 约 42 px。这是有意的固定宽度提示条取舍；
  若产品更在意"填满"，可改成按标题测量宽度居中内容（`layouts[state].title.GetMetrics()`），
  但状态切换会有 ~10 px 横向位移，不建议。
- **标题实际是 YaHei Bold 而非真 SemiBold**：系统字体没有 600 字重（见踩坑 #8）。
- **阴影为解析式纯黑软阴影**，不是 D2D Gaussian blur：观感在深浅底上均已核对；
  没有彩色阴影/多层阴影；hover 时阴影略加强已补偿。
- **`scale` 仅支持 1.0–4.0**：覆盖 100%–400% 的系统缩放；<1× 时安全边/最小字号不保证。
- **`--window-demo` 是最小集成验证**：主屏底部居中（非多屏 work area）、左键任意位置循环状态
  （未做药丸外点击穿透/拖拽）、hover 仅按矩形轮询、DPI 变化用轮询而非 `WM_DPICHANGED`
  消息重定位；真实产品请按 §6 的清单接入 Core Audio 状态、隐藏窗口 owner、work area 定位、
  命中测试和 `WM_DPICHANGED`。渲染核心（`render.rs`）不受这些演示限制影响。
- **没有实现主程序托盘/音频/配置**：本目录只负责徽章渲染原型与 ULW 集成验证，属于 task-2
  的交付范围；音频探针见 `experiments/audio-probe`（task-1），图标资产见 `assets/`（task-3）。
- **动态链接依赖**：`d2d1.dll`、`dwrite.dll`、`windowscodecs.dll`、`ole32.dll`、`user32.dll`、
  `gdi32.dll`（仅窗口 demo）——Windows 10/11 系统自带；无第三方运行库部署要求。

---

## 10. 文件清单

```
experiments/overlay-demo/
├─ Cargo.toml / Cargo.lock      # windows =0.62.2 (缓存), windows-numerics 0.3.1, png 0.18.1
├─ README.md                    # 本文件
├─ .gitignore                   # /target/
├─ src/
│  ├─ render.rs                 # ★ 核心渲染器（单文件可复制；不依赖 png/preview/CLI）
│  ├─ lib.rs                    # 模块导出：render / preview / window_demo + 重新导出
│  ├─ preview.rs                # PNG 直通转换/编码、桌面合成背景、评审拼图（非主工程必需）
│  ├─ main.rs                   # CLI：--render-preview / --render-one / --self-check / --window-demo
│  └─ window_demo.rs            # 可选 UpdateLayeredWindow 真窗口 demo（DIB + ULW + DPI + 点击/pulse）
├─ tests/
│  └─ render_invariants.rs      # 10 个集成测试（cargo test --release）
├─ preview/                     # 12 张生成物（见 §2）
│  ├─ muted.png  live.png  error.png                 # 必交三态（2×，RGBA 直通）
│  ├─ 1x-muted.png  1x-live.png  1x-error.png
│  ├─ composited-muted.png  composited-live.png  composited-error.png
│  ├─ showcase.png  variants.png  scales.png
└─ target/                      # cargo 构建产物（已 .gitignore；target/inspect 是内部核对裁图）
```

重新生成全部预览后，可这样快速复核必交件：

```powershell
# 绝对路径（Windows）
C:\Users\Administrator\workspace\justmute\experiments\overlay-demo\preview\muted.png
C:\Users\Administrator\workspace\justmute\experiments\overlay-demo\preview\live.png
C:\Users\Administrator\workspace\justmute\experiments\overlay-demo\preview\error.png
```

主工程接入只需：`src/render.rs` 整文件复制 + 7 个 windows feature + `windows-numerics`，
再按 §6 的 DIB/ULW 步骤调用 `BadgeRenderer::render`。
