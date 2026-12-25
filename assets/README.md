# JustMute 图标资产

JustMute（Windows 原生 Rust 麦克风静音小工具）的应用图标与系统托盘图标。
全部资产由 [`tools/generate_icons.py`](tools/generate_icons.py) 用 Python + Pillow + numpy
从**矢量几何**逐尺寸渲染生成：没有把一张大图缩成多个尺寸，也没有把一帧放大当作高分辨率帧。

![应用图标总览](preview/app-icon-preview.png)

![托盘三态在深色与浅色任务栏上的预览](preview/tray-preview.png)

## 设计

- **应用图标 `app.ico`**：深石板圆角方块上是粗壮的薄荷绿几何麦克风（胶囊主体 + 半圆托架 + 竖杆 + 底座），
  一道 45° 珊瑚红静音斜杠从左上切到右下，用与底色同色的镂空间隙与薄荷绿分开。
  大尺寸斜杠几乎贯穿对角；16/20 px 时斜杠自动缩短并略加粗，镂空收窄，让麦克风轮廓保留更多、仍一眼可辨。
- **托盘三态** 共用同一块深色圆角底与薄荷/珊瑚/琥珀三套状态色，全部自带**细浅色内描边**
  （顶部约 38% → 底部约 11% 的 `#DCE7F7` 叠加）：放在深色任务栏上靠稍亮的底色 + 细描边勾边，
  放在浅色任务栏上是高对比的深色小方块。
  - `tray-on.ico`（开启/正常）：薄荷绿麦克风。
  - `tray-off.ico`（静音）：珊瑚红麦克风 + 清晰的 45° 斜杠与镂空间隙。
  - `tray-error.ico`（错误/不可用）：琥珀色麦克风缩向左下，右上角一枚琥珀色圆徽 + 深色「!」，
    徽标外有镂空环把麦克风切开；16/20 px 使用更大的徽标和更粗的感叹号。
- **小尺寸光学修正**（不是简单缩放）：
  - `≤ 20 px` 使用加粗的 `MIC_SMALL` 几何；`≥ 24 px` 使用 `MIC_REGULAR`。
  - 应用图标 16/20 px 的斜杠端点收在 `0.23 → 0.77`、线宽 `0.098`、镂空 `0.158`；
    24–32 px 为 `0.21 → 0.79`、`0.086`、`0.140`；≥ 40 px 为 `0.175 → 0.825`、`0.140`，线宽 40 px 为 `0.078`、≥ 48 px 为 `0.074`。
  - 托盘静音 16/20 px 的镂空为 `0.158`，24/32 px 为 `0.154`，保证 16 px 下托架、竖杆与底座仍然分得开。
- **超采样 / 抗锯齿**：每一帧先在 `size × ss` 的母版上以 SDF（有符号距离场）解析求覆盖率并合成，
  再在预乘 alpha 下做 `ss × ss` 区域平均（box）下采样；`ss` 按尺寸为
  16 / 16 / 16 / 12 / 10 / 10 / 8 / 6 / 6（对应 16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256 px）。
- **安全边距**：`app.ico` 底色块在 256 px 下四周留 12 px 透明边距（内容包围盒 12..244，约 90.6%），
  不是过大的透明空洞；16–24 px 底色块内缩约 4.2%，32 px 起为 5%。
  托盘图标几乎满版（约 0.4–0.9 px 透明安全边，圆角外透明），让 16 px 的可用图形面积最大。
- **材质**：底色为深石板渐变（左上 `#283449` → 右下 `#10141D`），叠一层左上冷色柔光、
  各状态的低强度同色氛围光、薄荷/珊瑚/琥珀微光与轻微投影；256 px 母版边缘有约 2.2 px 的内描边高光。

### 配色

| 角色 | Hex | 用途 |
| --- | --- | --- |
| Mint 薄荷绿 | `#5BE7A9` | `app.ico` 麦克风、`tray-on.ico` 麦克风及光晕 |
| Coral 珊瑚红 | `#FF5D6C` | `app.ico` 静音斜杠、`tray-off.ico` 麦克风 + 斜杠 + 光晕 |
| Amber 琥珀 | `#FFB454` | `tray-error.ico` 麦克风、圆徽、光晕 |
| Slate top | `#283449` | 圆角底渐变起点（左上） |
| Slate bottom | `#10141D` | 圆角底渐变终点（右下） |
| Rim tint | `#DCE7F7` | 内描边叠加色（白色感，自顶部约 38% 衰减到底部约 11%） |
| Badge ink | `#151A23` | 错误徽标内的「!」深色 |

麦克风与斜杠的渐变为「同色系提亮 → 品牌基色 → 略压暗」，基色在图形中部保持为上述品牌色。

## 文件清单

| 文件 | 尺寸 / 内容 | 字节数 | 说明 |
| --- | --- | ---: | --- |
| [`app.ico`](app.ico) | 9 帧：16, 20, 24, 32, 40, 48, 64, 128, 256 | 136,828 | Windows 应用图标；16–128 为 32-bpp DIB，256 为 PNG |
| [`tray-on.ico`](tray-on.ico) | 4 帧：16, 20, 24, 32 | 9,622 | 托盘：开启/正常（薄荷绿麦克风） |
| [`tray-off.ico`](tray-off.ico) | 4 帧：16, 20, 24, 32 | 9,622 | 托盘：静音（珊瑚红麦克风 + 斜杠） |
| [`tray-error.ico`](tray-error.ico) | 4 帧：16, 20, 24, 32 | 9,622 | 托盘：错误/不可用（琥珀麦克风 + 「!」徽标） |
| [`preview/app-icon-256.png`](preview/app-icon-256.png) | 256×256 RGBA | 26,166 | `app.ico` 的 256 帧原样导出（逐像素一致） |
| [`preview/tray-on-32.png`](preview/tray-on-32.png) | 32×32 RGBA | 1,904 | `tray-on.ico` 的 32 帧原样导出 |
| [`preview/tray-off-32.png`](preview/tray-off-32.png) | 32×32 RGBA | 2,113 | `tray-off.ico` 的 32 帧原样导出 |
| [`preview/tray-error-32.png`](preview/tray-error-32.png) | 32×32 RGBA | 2,038 | `tray-error.ico` 的 32 帧原样导出 |
| [`preview/tray-preview.png`](preview/tray-preview.png) | 1360×684 RGB | 142,105 | 评审用展示板：三态在深色 `#14171D` / 浅色 `#F3F5F8` 面板上的 32 px 帧 **4× 最近邻**放大，并附真实 16/20/24/32 px 尺寸行 |
| [`preview/app-icon-preview.png`](preview/app-icon-preview.png) | 1280×930 RGB | 268,505 | 评审用展示板：256 px 主视图、16 px 帧 8× 最近邻像素检查、深/浅任务栏底色下 16–128 px 真实尺寸序列、色板与 ICO 帧列表 |
| [`tools/generate_icons.py`](tools/generate_icons.py) | Python 生成 + 校验脚本 | — | 唯一生成入口；可重复运行 / `--verify-only` |
| `README.md` | 本文件 | — | 资产说明、生成命令、验证记录 |

> 除展示板本身外，所有 PNG 的尺寸都是真实像素尺寸；展示板里只有明确标注「4× / 8× nearest」的放大图是最近邻放大，
> 其余（下方尺寸行、256 主视图、16 px 检查图）均为对应尺寸的原生渲染。
> 运行时应加载 `.ico`；`preview/` 下的 PNG 只用于评审、文档和截图。

## ICO 容器结构

- 标准 `ICONDIR`（`reserved=0`、`type=1`、`count=9/4`）+ 每条 16 字节 `ICONDIRENTRY` + 连续图像数据；
  目录覆盖整个文件，无空洞、无重叠，按尺寸升序存放。
- **16–128 px 帧**：32-bpp `BI_RGB` DIB —— 40 字节 `BITMAPINFOHEADER`（`biHeight = 2 × h`）+
  自下而上的 BGRA 像素 + 每行 4 字节对齐的 1-bpp AND 掩码（透明像素 bit=1）。
  这些帧不依赖 PNG 解码，兼容旧式图标消费方。
- **256 px 帧**：标准 RGBA PNG，目录项宽高字节写 0 表示 256（Windows Vista 及以上原生支持）。
- `app.ico` 各帧负载：16→1,128 B，20→1,720 B，24→2,440 B，32→4,264 B，40→6,760 B，48→9,640 B，
  64→16,936 B，128→67,624 B，256→26,166 B（PNG）。托盘 ICO 每帧：1,128 / 1,720 / 2,440 / 4,264 B，四帧共 9,622 B。
- 透明区域 RGB 清零；alpha 为 0 的圆角外区域与半透明抗锯齿边缘都写入正确（预乘下采样，无暗边）。

## 生成脚本

脚本：[`assets/tools/generate_icons.py`](tools/generate_icons.py)

- **路径**：所有工程路径都从脚本自身位置推导（`Path(__file__).resolve().parent.parent`），
  因此可在任意当前目录执行，不硬编码工程绝对路径。
- **依赖**：Python 3.10+、[Pillow](https://python-pillow.org/)、numpy。
  展示板的文字使用系统字体 Segoe UI（regular / semibold / bold）与 Consolas（从 `%WINDIR%\Fonts` 读取，
  缺失时自动回退到 Pillow 默认字体；只影响展示板排版，不影响 ICO 图标本身）。
- **产物**：`assets/app.ico`、`assets/tray-on.ico`、`assets/tray-off.ico`、`assets/tray-error.ico`、
  `assets/preview/` 下 6 张 PNG。`--verify-only` 只在内存里重渲染并校验，不写任何文件。

```powershell
# 在仓库任意位置均可（示例假设当前目录为 justmute 根）
cd C:\Users\Administrator\workspace\justmute

# 重新生成全部 ICO + 预览，并在写入后自动校验
python assets\tools\generate_icons.py

# 只校验现有交付物（结构 / 尺寸 / 逐像素 / Win32 加载 / 预览尺寸）
python assets\tools\generate_icons.py --verify-only
```

- 本机系统 `python`（3.12.0，Pillow 10.1.0，numpy 1.26.2）与内置运行时 Python
  （3.12.14，Pillow 12.3.0，numpy 2.3.5）均实际跑通；本次交付物由内置运行时生成。
  两套环境生成的 **所有 ICO 帧与 32/256 px 预览逐像素一致**；仅 PNG 压缩字节数略有差异
  （展示板有 17 个像素因字体栅格化差 ≤8/255）。完全一致的 SHA-256 需使用相同 Pillow 版本。
- 调整入口：脚本顶部 `APP_SIZES` / `TRAY_SIZES`、`MINT` / `CORAL` / `AMBER` / `SLATE_TOP` / `SLATE_BOTTOM`；
  `MIC_SMALL` / `MIC_REGULAR`（麦克风比例）；`slash_geometry()`（斜杠端点、线宽、镂空）；
  `badge_config()`（错误徽标几何）；`_tile_layers()`（底色渐变、柔光、内描边）。

## 验证记录（本次交付构建）

生成器内置校验在每次完整构建后自动执行并通过（`--verify-only` 可复跑）：

1. **容器结构**：解析 `ICONDIR` / `ICONDIRENTRY`，确认 `reserved=0, type=1`、尺寸升序无重复、
   DIB 头字段正确（40 B、`bpp=32 BI_RGB`、`biHeight=2h`）、PNG IHDR 尺寸正确、负载首尾相接覆盖整个文件。
2. **逐帧解码比对**：用独立解码路径（PNG→Pillow；DIB→手工解析 BGRA）解得 RGBA，与重新渲染的该尺寸母版
   **逐像素完全相等**（所有 9 + 4×3 帧）；Pillow 打开 ICO 列出的尺寸集合与预期一致。
3. **真实 Windows 加载**：`user32.LoadImageW(NULL, path, IMAGE_ICON, w, h, LR_LOADFROMFILE)`
   在全部尺寸上均返回非空 `HICON` —— `app.ico` 9/9，每个托盘 ICO 4/4。
4. **WPF 独立解码**：`System.Windows.Media.Imaging.IconBitmapDecoder` 解出
   `app.ico` **9 帧**：16×16, 20×20, 24×24, 32×32, 40×40, 48×48, 64×64, 128×128, 256×256（全部 `Bgra32`）；
   每个托盘 ICO **4 帧**：16, 20, 24, 32。`System.Drawing.Icon` 对托盘 4 个尺寸与 app 16–128 均返回正确尺寸
   （旧 GDI+ 的 `Icon` 会把 256 请求钳到 128，这是 GDI+ 自身限制；256 PNG 帧由 WPF 解码与 Win32 加载确认）。
5. **预览校验**：6 张 PNG 的格式/尺寸全部匹配（见上表）；4 张原样导出的 PNG 与对应 ICO 帧逐像素相等。
6. **可重复性**：同一 Python 环境连续两次完整构建，4 个 ICO + 6 张 PNG 共 10 个二进制产物 SHA-256 完全一致。
7. **透明与边距**：`app.ico` 256 帧 alpha 包围盒 `(12, 12)–(244, 244)`，四角 alpha=0，
   透明 14,936 px / 不透明 49,692 px / 半透明边缘 908 px；托盘 32 帧四角 alpha=0，
   每帧 76 透明 / 824 不透明 / 124 半透明像素，底色块几乎满版。

| ICO | 解析出的帧（尺寸 / 编码） | 字节数 | SHA-256 |
| --- | --- | ---: | --- |
| `app.ico` | 16 DIB, 20 DIB, 24 DIB, 32 DIB, 40 DIB, 48 DIB, 64 DIB, 128 DIB, 256 PNG | 136,828 | `cce8ff688b1653f289174d9184f997dd7c716a8a3c59f2a5d8dbd8959bb70afe` |
| `tray-on.ico` | 16 DIB, 20 DIB, 24 DIB, 32 DIB | 9,622 | `fd1e257d72a817d9102aafb66255928e581e95e437b5848285d94c06733a49f6` |
| `tray-off.ico` | 16 DIB, 20 DIB, 24 DIB, 32 DIB | 9,622 | `c0d854b1ffc4587e3a706d9d7840a312d36ac238836037b617914399fd8b1b06` |
| `tray-error.ico` | 16 DIB, 20 DIB, 24 DIB, 32 DIB | 9,622 | `7ead982fc11d1753dd2a8b4f0b724bdc822e76d29027bf07ff2e4e6b1ad69545` |

| 预览 PNG | 尺寸 | 字节数 | SHA-256 |
| --- | --- | ---: | --- |
| `app-icon-256.png` | 256×256 RGBA | 26,166 | `618b37e014672898a84cfbe69dc6933d8b362d70a8507adaa34ebef8772c121a` |
| `tray-on-32.png` | 32×32 RGBA | 1,904 | `fc8dc34fca52112ad74d605d8f1a90e663323929a1396c88f5dc414812eedeb8` |
| `tray-off-32.png` | 32×32 RGBA | 2,113 | `adf98ac366efc156d1394ffaa91e9da1a9b501cb7373ffae398e628c50934c59` |
| `tray-error-32.png` | 32×32 RGBA | 2,038 | `b874eec12fe766b45a4ce2e8a54aa40f2a6c4ad22c08ab72c4fb2fef8de47c2e` |
| `tray-preview.png` | 1360×684 RGB | 142,105 | `b865a00592ef757627a4932cf4108ea6ad3ed0ddb8b5b7964377c671ebf03d92` |
| `app-icon-preview.png` | 1280×930 RGB | 268,505 | `37ba7f17115882df1cd3c0f412338d5d74a6dcb84a292e74ee66f0f9d1264997` |

> SHA-256 对应本次交付文件（内置运行时：Pillow 12.3.0 / numpy 2.3.5）。用其他 Pillow 版本重新生成时，
> 图标像素一致，但 PNG 编码字节可能不同，哈希随之变化。

## 设计取舍备忘

- 错误态最初试过「感叹号直接替代胶囊」的变体，但在 16 px 下托架 + 竖条看起来像三叉戟，
  语义不明确；最终改为完整的琥珀麦克风 + 右上角「!」圆徽（带镂空环、分尺寸加粗），三态都保持麦克风轮廓。
- 静音斜杠的镂空从宽到窄试验过多轮：太宽时 16 px 麦克风被切碎，太窄时珊瑚红与薄荷绿在 32 px 会粘连；
  当前按尺寸分档的端点/线宽/镂空是两者折中的结果。斜杠切割后胶囊左下角可能残留的小碎片已沿镂空边裁掉，
  竖杆从托架弧线内侧起笔，避免在镂空处出现尖角缺口。
- 大尺寸的微光与投影刻意压低（避免 128/256 看起来发糊或过度发光），小尺寸则关闭额外光晕与投影，
  只保留底色上轻微的径向状态光，保证 16 px 的对比度和边缘清晰度。
