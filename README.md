# JustMute

> 一键静音，随时开口。

JustMute 是一个 **Rust + 原生 Win32** 编写的 Windows 麦克风快捷静音工具：按下全局快捷键即可在系统采集端点上静音 / 恢复麦克风；始终置顶的原生悬浮徽章显示真实状态，并可用光环和背景填充实时显示说话音量；三套可选主题（原版曜夜、清亮浅色晴空、清亮深色极光）让悬浮框适配不同桌面；静音与开启都有简短的声音提示。

它不使用 Electron、WebView、Python 运行时或后台服务，只依赖 Windows 自带的 Direct2D / DirectWrite / WIC / Core Audio，发布版单文件约 0.6 MB（静态链接 CRT）。

<img src="docs/screenshots/badge-states.png" width="860" alt="悬浮徽章三态：已静音、麦克风开启、麦克风不可用">

<img src="docs/screenshots/badge-themes.png" width="860" alt="三套可选主题：曜夜（原版）、晴空（清亮浅色）、极光（清亮深色），每列三态">

## 目录

- [功能](#功能)
- [快速开始](#快速开始)
- [使用方式](#使用方式)
- [设置窗口](#设置窗口)
- [配置文件](#配置文件)
- [命令行](#命令行)
- [实现说明](#实现说明)
- [构建与测试](#构建与测试)
- [验证记录](#验证记录)
- [已知限制与注意事项](#已知限制与注意事项)
- [目录结构](#目录结构)

## 功能

- **系统采集端点级静音**：通过 Windows Core Audio 的 `IAudioEndpointVolume::SetMute / GetMute` 直接控制麦克风输入端点，对所有使用该端点的应用生效（Teams、Zoom、浏览器会议、录音机等），无需逐个应用适配。
- **真实状态回读**：每次切换后立即从 Windows 回读实际静音状态；每 450 ms 轮询同步外部变化（耳机线控、系统声音设置、其他工具）和设备热插拔。悬浮窗永远只展示 Windows 实际报告的状态。
- **全局快捷键**：默认 `Ctrl+Alt+M`，可在设置中重新录制。使用 `RegisterHotKey` + `MOD_NOREPEAT`，不安装键盘钩子、不需要管理员权限。
- **始终置顶的悬浮状态徽章**：原生 Direct2D + DirectWrite + WIC 离屏渲染，`UpdateLayeredWindow` 逐像素透明合成；不抢焦点、不出现在任务栏/Alt+Tab；已静音为醒目的珊瑚红「已静音 / 可以放心交谈」，开启为薄荷绿「麦克风开启 / 正在使用麦克风」，不可用为琥珀色「麦克风不可用 / 请检查输入设备」。
- **可选主题**：原版「曜夜」保留 22 px 默认圆角与深色玻璃；新增「晴空」（清亮浅色玻璃、默认 12 px 小圆角、深色文字与饱和青绿/珊瑚/琥珀强调色）和「极光」（清亮蓝渐变、默认 12 px 小圆角、极光薄荷/粉/金强调色）。在设置里选择，点击「应用」或「保存并应用」后立即切换；原版始终可切回。
- **可调圆角**：悬浮框圆角半径 **0–25 DIP** 连续可调（0 为直角，25 为全圆），设置里用滑杆调整并实时显示 DIP 数值；默认随主题（曜夜 22、晴空/极光 12），切换到新主题时自动采用该主题默认值，也可点「主题默认」恢复。声量填充条随当前圆角自适应，并被裁切在药丸外轮廓内——窄填充或任意自定义圆角下四角都不会溢出（修复了此前曜夜 22 px 圆角下低音量填充越界的问题）。
- **可调不透明度（0–100%）**：设置里用滑杆调整悬浮窗不透明度，右侧实时显示百分比；**0% 完全透明**、100% 完全不透明，支持任意整数百分比。0% 时悬浮窗完全不可见且自动鼠标穿透，不会挡住下方窗口；仍可用快捷键与托盘，调高不透明度并应用后即恢复显示与交互。0% 时声量采样也会停止并释放共享采集流。
- **「应用」即时预览**：设置窗口底部新增「应用」按钮——立即应用并保存当前修改，但**不关闭设置窗口**，方便一边调不透明度、圆角或主题一边看悬浮窗效果；「保存并应用」生效后关闭窗口；「取消」、Esc 或关闭标题栏只丢弃尚未应用的修改。
- **实时声量可视化**：麦克风开启时，在图标周围显示随音量增大而变大、变亮的光环，或让强调色背景从左侧按音量比例向右填充（默认「光环 + 填充」）。可在设置中选「关闭 / 光环 / 背景填充 / 光环 + 填充」；静音或不可用时自动归零。只在可视化开启、悬浮窗显示且麦克风开启时以共享模式读取采集端点峰值（不读取样本内容、不录音、不保存）；关闭可视化、隐藏悬浮窗、不透明度为 0% 或静音后立即释放采集流。
- **可交互徽章**：默认左键单击切换静音、按住拖动移动、位置记忆、右键打开菜单；也可开启「点击穿透」锁定位置（此时无法从徽章响应鼠标，改用快捷键或托盘）。
- **提示音**：内置合成的 48 kHz PCM 提示音——静音为下行双音，开启为上行双音，操作失败为低沉双音；可开关、调音量、试听。不依赖系统提示音方案，也没有外部音频文件。
- **托盘图标与菜单**：三态托盘图标（开 / 静音 / 不可用）；左键单击切换；右键菜单包含切换静音、显示悬浮窗、点击穿透、提示音、开机自启动、设置、退出。若 JustMute 的权限低于任务栏，会明确提示；低完整性（工作区 Low 标签）情况给出安装副本 / 修复标签指引，普通权限不匹配时支持以管理员身份重启并校验新进程权限。
- **原生设置窗口**：快捷键录制、输入设备选择、提示音开关/音量/试听、悬浮窗开关/点击穿透/不透明度滑杆（0–100%）/重置位置/外观主题/声量可视化/圆角滑杆、应用/保存/取消、开机启动、退出时恢复麦克风。支持 Enter 保存并应用、Esc 取消、Tab 切换控件。
- **配置持久化与开机自启**：配置保存在 `%APPDATA%\JustMute\config.json`；如果之前因权限问题落在备用目录（如 exe 下的 `JustMuteData`、`%LOCALAPPDATA%\JustMute`），会在下次启动时比较修改时间，自动迁移最新的有效配置。开机自启写入当前用户的 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，不需要管理员权限。
- **单实例与命令行**：重复启动会唤起已有实例的设置窗口；`--toggle` 可让正在运行的实例切换静音，`--quit` 优雅退出。即使运行实例是管理员权限而第二次启动是普通权限，单实例通信和命令行仍能工作。
- **隐私友好**：不录音、不保存音频、不上传、不联网。只读取设备名称、端点静音状态并执行静音切换；声量可视化开启且麦克风开启时，会保持一条共享模式采集流让 Windows 端点峰值表有读数，但只调用 `GetPeakValue`，不读取、不保存音频样本。日志只记录本工具的状态切换与错误（不记录音量）。

## 快速开始

1. 从 [GitHub Releases](https://github.com/BetaD46/justmute/releases/latest) 下载并解压 `JustMute-v0.1.0-win-x64.zip`，运行其中的 `JustMute.exe`（Windows 10/11 x64；实测环境为 Windows 11 23H2）。首次启动会显示设置窗口和悬浮徽章。若弹出托盘权限提示：如果提示当前 exe 带 Low 完整性标签，请改用安装副本或运行 `scripts\build.ps1`；如果只是权限低于任务栏，点「是」以管理员身份重启并确认 UAC。详见[托盘图标看不到？](#托盘图标看不到)。
2. **确认要控制的麦克风**：默认跟随 Windows 的「默认通信」输入设备。可在「设置 → 麦克风 → 控制的输入设备」中确认或固定某一只麦克风。
3. 按 `Ctrl+Alt+M` 切换静音 / 恢复；也可以单击托盘图标或（未开启点击穿透时）左键单击悬浮徽章。
4. 建议先做一次真实收音验证：打开录音机或会议软件的麦克风测试，静音后确认录到静音，恢复后确认声音回来。仅看会议软件自己的麦克风图标不一定准确——见[已知限制](#已知限制与注意事项)。
5. 退出：右键托盘图标 →「退出 JustMute」，或运行 `JustMute.exe --quit`。默认在优雅退出时恢复由本工具造成的静音。

没有安装步骤，也没有后台服务；关闭程序即退出。若 Windows SmartScreen 提示发布者未知，是因为本地构建的 exe 未签名，可检查源码与构建脚本。

## 使用方式

### 悬浮徽章

| 操作 | 效果 |
|---|---|
| 左键单击 | 切换静音 / 恢复（未开启点击穿透时） |
| 按住左键拖动 | 移动徽章，松开后自动记住位置 |
| 右键 | 打开与托盘图标相同的菜单 |
| 点击穿透开启时 | 鼠标直接透过徽章，徽章不响应点击/拖动；请用快捷键、托盘或设置操作 |

徽章默认位于主显示器工作区右下角（距工作区边缘 20 DIP）。拖动或「恢复默认位置」会写回配置；断开副屏后位置会自动限制到最近的可用工作区。

开启「显示悬浮状态窗」关闭时，徽章隐藏但仍保留托盘图标与快捷键。Windows 11 可能把新托盘图标放进溢出区，因此悬浮徽章是主要的常驻状态显示方式。

### 声量可视化、主题与圆角

<img src="docs/screenshots/badge-levels.png" width="860" alt="声量可视化：三行依次为曜夜、晴空、极光；三列为音量 0、约一半、满量。左列为静止，后两列出现图标光环和从左向右增长的背景填充">

麦克风开启时，徽章可以实时反映输入音量；已静音或不可用时不会显示声量：

- **光环**：围绕麦克风图标的圆环会随音量增大而扩张、加粗、变亮，同时图标背后的强调色光晕增强、图标本身略微提亮。静止时完全不可见。
- **背景填充**：强调色背景从药丸左侧按音量比例向右填充，像进度条；音量越大，填充占比和颜色浓度越高。填充位于文字与图标下方，保持可读。
- **光环 + 填充**（默认）：两者同时显示，反馈最明显；也可以只留其中一种或完全关闭。关闭后画面与早期版本（level=0）一致。
- **电平映射与平滑**：Windows 端点给出的原始峰值按 `-42 dBFS..-5 dBFS` 映射到 `0..1` 并施加 `x^0.85` 曲线；环境底噪通常不亮，说话时才会明显。渲染层做快起慢落（约 28 ms 起、140 ms 落）平滑，避免逐帧抖动。

> 当前这台机器的悬浮窗不透明度为 65%，颜色反馈会比 85%/94% 更克制；在设置里调高不透明度即可让光环和填充更醒目。

主题在「设置 → 悬浮状态窗 → 外观主题」中选择，圆角与不透明度分别用相邻的滑杆调整。它们在点击「应用」或「保存并应用」后立即生效：

| 主题 | 默认圆角 | 视觉 |
|---|---|---|
| **曜夜（原版）** | 22 px | 原始深色玻璃，22 px 大圆角，薄荷绿 / 珊瑚红 / 琥珀色；保留为默认，旧配置不会自动改变 |
| **晴空（清亮浅色）** | 12 px | 冰白 → 浅蓝玻璃渐变，深色文字；青绿 / 珊瑚红 / 琥珀强调色，配冷色描边与柔和阴影 |
| **极光（清亮深色）** | 12 px | 清亮蓝 → 深海蓝玻璃渐变，更贴近 Windows 11 的小圆角卡片；薄荷青 / 亮粉 / 金色强调色 |

#### 不透明度（0–100%）

- 拖动「不透明度」滑杆在 **0–100%** 间调整，右侧实时显示 `65%` 这样的百分比；方向键微调 1%，PageUp/PageDown 调整 10%。
- `0%` 为完全透明，`100%` 为完全不透明；默认 94%，本机当前配置的 65% 以及旧版本保存的其他值都会原样保留。
- 滑杆改动先是草稿，点击「应用」或「保存并应用」才生效。点「应用」会保持设置窗口打开，可继续拖动、对比。
- **0% 的特殊行为**：悬浮窗仍存在，但完全不可见，并在命中测试中自动穿透鼠标，避免一块看不见的区域挡住下方窗口。用户的「点击穿透」复选框偏好不会被改写；把不透明度调到 >0% 并应用后，悬浮窗以及原来的点击/拖动行为一起恢复。如果处于 0% 且暂时找不到悬浮窗：再次运行 JustMute 或从托盘菜单打开设置，调高不透明度即可；快捷键与托盘始终可用。
- 0% 时不再需要声量显示，JustMute 会停止 33 ms 电平定时器并释放共享采集流；恢复到 >0% 后自动重新启动。

#### 圆角可调（0–25 DIP）

<img src="docs/screenshots/badge-radii.png" width="860" alt="圆角可调：三行依次为曜夜、晴空、极光；四列圆角半径为 0、12、22、25 DIP，均同时显示一半音量的填充条与光环">

- 拖动「圆角」滑杆可在 **0–25 DIP** 之间选择，右侧实时显示当前值，例如 `12 DIP`；按方向键微调 1 DIP，PageUp/PageDown 调整 4 DIP。
- 圆角默认跟随主题：曜夜 22、晴空/极光 12。**切换主题会恢复该主题的默认圆角**；随后可继续拖动滑杆自定义，点「主题默认」可一键恢复。
- 自定义圆角保存后写入 `config.json` 的 `overlay_corner_radius`；未自定义（等于主题默认）时保存为 `null`，以后切换主题会自动使用新主题默认圆角。
- **填充条适配**：填充条的内圆角跟随当前圆角（`radius - 2`），右端圆角受填充宽度限制；同时填充被几何图层裁切到完整药丸外轮廓，因此渲染顺序/形状在 0、6、12、22、25 等任意半径与很窄的音量填充下都不会超出外框。`overlay-demo --self-check` 对 3 主题 × 5 半径 × 4 音量共 60 组做逐像素“外轮廓之外必须与无填充基线逐字节一致”的回归检查。

<img src="docs/screenshots/badge-level-modes.png" width="860" alt="声量显示模式（音量 0.65）：关闭、仅光环、仅背景填充、光环 + 填充；上排晴空，下排极光">

> **麦克风使用指示**：Windows 的采集端点只在至少有一个采集流时提供实时峰值。为了在没有会议软件占用麦克风时也能看到声量，JustMute 会在「麦克风开启 + 悬浮窗显示且不透明度 >0% + 声量可视化未关闭」时以 **共享模式** 打开一条采集流。它不调用 `GetBuffer` 读取音频样本，只读端点峰值；不会独占麦克风，也不影响会议软件采集。静音、隐藏悬浮窗、把不透明度设为 0% 或关闭可视化后，这条流会立即停止。启用期间，Windows 任务栏或隐私指示里可能显示麦克风正在使用，这是预期行为。

### 快捷键

- 默认 `Ctrl+Alt+M`。
- 重新设置：设置窗口 →「快捷键」→ 点击按钮 → 按下新组合键；`Esc` 取消。录制期间旧快捷键会暂时注销，结束或取消后恢复。
- 快捷键必须有至少一个修饰键（Ctrl / Alt / Shift / Win），或者是不带修饰键的 `F1`–`F24`；禁止普通字母/数字单键、单独的修饰键和 Esc。
- 如果启动时注册失败（被其他程序占用），会在托盘弹出提示并写入日志；在设置中改成别的组合即可。保存新快捷键失败时会自动回滚到旧快捷键，不会让程序处于「热键失效」状态。

### 输入设备与静音语义

- 默认：跟随 Windows **默认通信**采集端点（`eCapture` + `eCommunications`）；如果查询失败，回退到默认控制台采集端点。
- 可在设置中固定某一只麦克风（适用于会议软件内部固定了另一只麦克风的情况）。固定设备不可用时，徽章变为「麦克风不可用」，不会悄悄去静音别的设备。
- 静音发生在**系统输入端点**上：所有共享模式采集该端点的程序都会收到静音后的音频。会议软件自身的界面可能仍显示「未静音」，但它收到的已经是静音后的流。
- 当本工具持有静音且设备目标变化（例如默认通信设备切换）时，会尝试恢复旧端点并将静音意图延续到新端点，避免新麦克风悄悄变成开启。
- 只有本工具造成的静音才会在退出时恢复；如果静音来自耳机线控、系统设置或别的工具，本工具不会擅自取消它。
- 强制结束进程不会执行退出恢复；此时麦克风可能保持静音，重新打开 JustMute 切换一次或到系统声音设置中恢复即可。

### 托盘图标

- 左键单击：切换静音。
- 右键：打开菜单。  
  「静音麦克风 / 恢复麦克风」带当前快捷键；下方为「显示悬浮状态窗」「悬浮窗点击穿透」「提示音」「开机自启动」的开关，以及「设置…」「退出 JustMute」。
- 菜单第一行是只读状态：「● 已静音 · 设备名」「● 麦克风开启 · 设备名」或「● 麦克风不可用：原因」。
- 再次运行 `JustMute.exe`（不带命令行参数）：不启动第二个实例，只把已有实例的设置窗口带到前台。

### 托盘图标看不到？

1. 先看任务栏右侧 `^`（隐藏的图标）里有没有 JustMute。Windows 11 默认可能把新托盘图标放进这里；可以把图标拖到任务栏，或到「设置 → 个性化 → 任务栏 → 其他系统托盘图标」中打开。
2. 如果 `^` 里也没有，并且日志出现 `Shell_NotifyIconW(NIM_ADD) 失败（错误 5）`，这是 Windows 的**完整性级别限制**：任务栏（`explorer.exe`）权限高于 JustMute 时，低权限进程无法向高权限任务栏注册图标。本机 Explorer 以 High（管理员级）运行；普通 UAC 环境（Explorer 也是 Medium）不会遇到这个问题。
3. **本机工作区还有一个额外因素**：工作区目录及其文件继承了 **Low 完整性标签**。在 PowerShell 中启动 `target\release\justmute.exe` 时，即使 PowerShell 是管理员/高完整性，生成的进程也是 Low（0x1000）；对同一个带 Low 标签的工作区 exe 做提权重启，实测仍可能得到 Low 进程，所以托盘一直注册失败。可在 PowerShell 里用 `icacls "C:\Users\Administrator\workspace\justmute\target\release\justmute.exe"` 查看是否带 `Mandatory Label\Low Mandatory Level`。可用任意一种方式解决：
   - 运行安装在普通位置的副本：`%LOCALAPPDATA%\Programs\JustMute\JustMute.exe`（没有 Low 标签，高权限启动后是 0x3000，托盘正常）；
   - 在管理员 PowerShell 中把 exe 标签抬高后，再从管理员/高完整性 PowerShell 启动：

     ```powershell
     icacls "C:\Users\Administrator\workspace\justmute\target\release\justmute.exe" /setintegritylevel High
     ```

     这会把启动的进程变成 High（0x3000），`NIM_ADD` 即可成功。**重新 `cargo build` 会重新生成 exe 并继承工作区的 Low 标签**，所以请用 `scripts\build.ps1` 构建：它会检测到 Low 标签并自动把 `target\release\justmute.exe` 与 `dist\JustMute.exe` 提到 High；`scripts\build.ps1 -Install` 还会更新 `%LOCALAPPDATA%\Programs\JustMute\JustMute.exe`。
4. 新版程序的自动行为：失败只记录一次日志，不再周期性重试（只在 Explorer 重建任务栏时再尝试）；设置窗口底部显示「托盘图标未显示：权限低于任务栏……」；启动时：
   - 如果当前进程是 Low 完整性：弹出说明，给出安装副本路径、`icacls` 修复命令和 `scripts\build.ps1` 提示，不再假装 UAC 一定能解决；
   - 如果当前权限只是低于任务栏（非 Low）：询问是否以管理员身份重新启动；若新进程未获得 High 完整性，会终止它并保留当前实例，同时显示失败原因，不会悄悄切换到一个仍然没有托盘的副本。

## 设置窗口

<img src="docs/screenshots/settings-live.png" width="560" alt="JustMute 设置窗口（麦克风开启）">

<img src="docs/screenshots/settings-muted.png" width="420" alt="JustMute 设置窗口（已静音）">

设置项：

| 设置 | 说明 |
|---|---|
| 快捷键 | 全局切换麦克风静音的按键组合 |
| 控制的输入设备 | 跟随默认通信麦克风，或固定某一只活动采集端点；固定设备不可用时显示「已固定的麦克风（当前不可用）」 |
| 切换时播放提示音 | 总开关；关闭后静音/开启/失败均不播放提示音 |
| 音量 | 轻 (30%) / 适中 (55%) / 明显 (80%) / 最响 (100%)；可用「试听」预听下一步动作对应的提示音 |
| 显示悬浮状态窗（始终置顶） | 开关悬浮徽章；关闭后只保留托盘与快捷键 |
| 点击穿透（锁定位置，不在悬浮窗响应鼠标） | 开启后徽章不接收点击、拖动、右键；可通过托盘或设置再次关闭 |
| 不透明度 | 0–100% 滑杆，右侧实时显示百分比；0% 完全透明并自动鼠标穿透，100% 完全不透明；默认 94% |
| 外观主题 | 「曜夜（原版）」「晴空（清亮浅色）」「极光（清亮深色）」；应用/保存后立即切换，原版保留 |
| 声量可视化 | 关闭 / 光环 / 背景填充 / 光环 + 填充（默认）；仅在麦克风开启时显示，应用/保存后生效 |
| 圆角 | 0–25 DIP 滑杆（0 为直角、25 为全圆），实时显示 DIP；默认随主题（22 / 12），切换主题恢复主题默认；「主题默认」按钮一键恢复 |
| 恢复默认位置 | 将徽章移回主显示器工作区右下角，应用/保存后清除自定义坐标 |
| 登录 Windows 时自动启动 JustMute | 写入/移除当前用户 Run 项；启动时自动同步到当前 exe 路径 |
| 退出时恢复由 JustMute 静音的麦克风 | 默认开启；关闭后退出时保持当前静音状态 |
| 应用 / 保存并应用 / 取消 | 「应用」立即生效并保存、**不关闭窗口**；「保存并应用」生效后关闭窗口；「取消」丢弃尚未应用的修改（已应用的不会回滚） |

设置窗口是非模态的：打开它时，悬浮徽章和快捷键仍然可用。标题栏右侧会实时显示当前状态（● 麦克风开启 / ● 已静音 / ● 麦克风不可用）。「应用」和「保存并应用」共用同一套流程：

1. 校验并尝试注册新快捷键（失败则回滚并保留窗口显示错误）；
2. 应用开机启动变更（失败则回滚快捷键）；
3. 更新输入设备、悬浮窗（含主题、声量可视化、圆角、不透明度）、提示音与退出恢复设置；
4. 写入 `config.json`。

「应用」完成以上步骤后**保持设置窗口打开**，方便继续调整并即时查看修改效果；「保存并应用」成功后关闭窗口。取消、关闭标题栏或 Esc 只丢弃**尚未应用**的修改（不会写入配置，也不会撤销已经点过「应用」的内容）；如果当时正在录制快捷键，会恢复旧的快捷键注册。

## 配置文件

位置：`%APPDATA%\JustMute\config.json`。若该目录不可写，会依次尝试 `%LOCALAPPDATA%\JustMute`、`%TEMP%\JustMute`、exe 同目录的 `JustMuteData`。日志文件为同目录下的 `justmute.log`（超过约 1.5 MB 会轮转成 `justmute.old.log`）。配置文件接受带 UTF-8 BOM 的文本（记事本另存后仍可解析）。

启动时会同时查看主目录、上述备用目录以及 exe 同目录的 `JustMuteData` 中的 `config.json`，选取**修改时间最新的有效配置**。如果最新配置不在当前主目录（例如普通权限实例把设置写到了备用目录，随后以管理员身份重启），会把该配置迁移写入主目录。这样提权重启或更改运行位置不会丢掉快捷键、悬浮窗位置等设置。

默认配置：

```json
{
  "hotkey": { "ctrl": true, "alt": true, "shift": false, "win": false, "vk": 77 },
  "mute_device": null,
  "overlay_enabled": true,
  "overlay_click_through": false,
  "overlay_x": null,
  "overlay_y": null,
  "overlay_opacity": 94,
  "overlay_theme": "midnight",
  "overlay_corner_radius": null,
  "overlay_level_visualization": "both",
  "cues_enabled": true,
  "cue_volume": 55,
  "start_on_login": false,
  "restore_on_exit": true
}
```

| 字段 | 含义 |
|---|---|
| `hotkey` | 修饰键布尔值与 Windows 虚拟键码 `vk`；`77` 为 `M` |
| `mute_device` | `null` = 跟随默认通信麦克风；字符串 = 固定的采集端点 ID |
| `overlay_enabled` | 是否显示悬浮徽章 |
| `overlay_click_through` | 是否点击穿透（锁定位置） |
| `overlay_x`, `overlay_y` | 徽章左上角的物理像素坐标；`null` = 默认右下角 |
| `overlay_opacity` | 0–100，百分比；`0` = 完全透明（并自动鼠标穿透），`100` = 完全不透明；默认 94 |
| `overlay_theme` | `midnight`（曜夜·原版）/ `daylight`（晴空）/ `aurora`（极光） |
| `overlay_corner_radius` | 圆角半径（DIP），`0`–`25`；`null` = 跟随主题默认（曜夜 22、晴空/极光 12）。自定义后写入整数；等于主题默认时保存为 `null` |
| `overlay_level_visualization` | `off` / `halo`（光环）/ `fill`（背景填充）/ `both`（光环 + 填充） |
| `cues_enabled`, `cue_volume` | 提示音开关与音量（0–100） |
| `start_on_login` | 开机自启动偏好 |
| `restore_on_exit` | 退出时是否恢复本工具造成的静音 |

无效或缺失的字段回退默认值；**旧版配置没有 `overlay_theme` / `overlay_corner_radius` / `overlay_level_visualization` 时**，会分别回退到 `midnight` / 跟随主题默认（22）/ `both`（原版外观不变，同时启用声量反馈）。已经在用 `daylight`/`aurora` 而没有圆角字段的配置会自动采用 12 DIP 默认值，不会跳成 0 或 22。旧版下拉框只提供 55–100% 不透明度；现在 0–54 也会原样保留，原有的 55–100 数值不受影响。无法解析的文件会备份为 `config.invalid.json` 并使用默认配置。一般建议通过设置窗口修改。

## 命令行

命令行参数作用于**已运行的实例**；没有运行中的实例时，`--toggle` 与 `--quit` 直接退出（仅写一条日志），不会启动 GUI。

```powershell
JustMute.exe                 # 启动；若已有实例则唤起它的设置窗口
JustMute.exe --toggle        # 让正在运行的实例切换一次静音/恢复
JustMute.exe --quit          # 让正在运行的实例优雅退出（按设置恢复麦克风）
JustMute.exe --autostart     # 静默启动，不自动打开设置窗口（供开机启动项使用）
```

`--toggle` 不改变正在进行的快捷键录制，也不会在录制快捷键时误切换静音；设置窗口录制期间会被忽略。

内部参数（供程序自动提权重启使用，一般无需手动指定）：`--elevated-restart` 表示这是一次管理员交接启动，即使旧实例的互斥量还在也继续启动；`--adopt-mute` 表示接管旧实例留下的静音所有权，使重启后退出时仍能正确恢复。

## 实现说明

### 架构

```text
全局热键 RegisterHotKey ─┐
托盘图标 / 悬浮窗点击 ────┼─▶ App（主线程状态机）
命令行 --toggle ──────────┘       │
                                 ├─ AudioController：Core Audio 端点 SetMute / GetMute / 轮询同步；可选共享采集流的端点峰值
                                 ├─ Overlay：Direct2D 主题渲染 + 声量光环/填充 → UpdateLayeredWindow
                                 ├─ SoundPlayer：合成 WAV → PlaySoundW
                                 ├─ Tray：Shell_NotifyIconW + 菜单
                                 └─ Settings：原生 Win32 控件 + GDI 绘制的卡片/标题
```

整个程序只有一个 UI 线程，没有后台工作线程：COM 以 MTA 初始化；Direct2D 使用单线程工厂；定时器（450 ms 状态轮询、33 ms 声量采样、16 ms 脉冲动画、500 ms 设置窗口状态刷新）都在 UI 线程的消息循环中处理。轻量且便于推理。

### 音频（`src/audio.rs`）

- `IMMDeviceEnumerator` → 解析目标：固定 ID 用 `GetDevice` 并检查活动状态；默认模式用 `GetDefaultAudioEndpoint(eCapture, eCommunications)`，失败时回退 `eConsole`。
- `IMMDevice::Activate::<IAudioEndpointVolume>` → `SetMute(bool, null)`；随后 `GetMute()` 回读。若回读与期望不一致，视为失败，不更新乐观状态。
- 读取设备友好名称：`OpenPropertyStore` → `PKEY_Device_FriendlyName` → `PropVariantToString`（`PROPVARIANT` 由 windows crate 自动清理）。
- 每 450 ms 轮询 `GetMute` 与当前目标设备 ID：
  - 外部静音变化会更新 UI，并在提示音开启时播放对应提示音；
  - 设备切换会重新打开端点；若本工具当前持有一个静音，会尝试解除旧设备并静音新设备；
  - 读取失败 / 目标不可用 / 固定设备丢失时进入「麦克风不可用」状态，不假装已静音。
- 所有权：只有本工具成功切到静音时才记录 `owned_mute`；成功恢复或检测到外部取消静音即清除。退出恢复只作用于这个所有权。
- 没有注册 `IAudioEndpointVolumeCallback`：轮询在跨驱动/虚拟设备场景更省心。热键、点击与 CLI 的切换路径仍是「SetMute → 立即 GetMute 回读」；轮询只负责外部变化同步，因此热键响应不做 450 ms 等待。
- **声量采样（仅显示层）**：`open_endpoint` 额外通过 `IMMDevice::Activate::<IAudioMeterInformation>` 取得峰值表；`peak_level()` 读取 `GetPeakValue()`（0–1）。Windows 的采集端点峰值表只有在存在采集流时才有读数，因此当**麦克风已开启 + 悬浮窗显示且不透明度 >0% + 声量可视化未关闭**时，`ensure_level_meter()` 会用 `IMMDevice::Activate::<IAudioClient>` 以 `AUDCLNT_SHAREMODE_SHARED` 打开一条 200 ms 缓冲的采集流，仅用于触发峰值表，不调用 `IAudioCaptureClient::GetBuffer`、不读取样本。共享模式不会独占设备，可与会议软件共存。不透明度 0% 时 `level_timer_wanted()` 为 false，定时器停止并释放该流。
- 采集流严格按需：静音 / 设备不可用 / 悬浮窗隐藏 / 可视化关闭（`off`）时立即 `Stop()` 并释放；设备切换或重启时会按新端点重新创建。这样不会在后台长期占用麦克风，也不会在静音时显示“正在使用麦克风”。启动采集流失败只警告一次（不影响静音、快捷键和悬浮窗），直到状态变化或重新开启可视化才再尝试。
- 电平映射与平滑：`input_level_from_peak()` 将峰值按 `-42..-5 dBFS` 归一化并使用 `x^0.85` 感知曲线；原始峰值为 0.001 左右的环境底噪映射为 0，约 0.02 的轻语音会得到可见反馈，0.5 以上接近满量。`Overlay::set_level()` 用 28 ms（起）/140 ms（落）的一阶包络平滑，33 ms 定时器驱动重绘；静音或错误时立即清零，不让旧光环残留。

### 悬浮徽章（`src/overlay.rs` + `src/render.rs`）

- 渲染：`BadgeRenderer` 用 Direct2D 1.0 在 WIC 32bpp PBGRA 位图上绘制圆角药丸、玻璃高光、麦克风图标（几何路径）、文字（DirectWrite，Microsoft YaHei UI，grayscale AA）和状态脉冲；再用解析式圆角 SDF 叠加柔和阴影。输出为**预乘 BGRA、top-down、无行填充**。
- 主题：`OverlayTheme`（`midnight` / `daylight` / `aurora`）对应三套 `ThemeSpec`：默认圆角（22 / 12 / 12 DIP）、背景（纯色深玻璃 / 冰白→浅蓝渐变 / 清亮蓝→深海蓝渐变）、描边、文字、三态强调色、光晕、填充与阴影强度。`Midnight` 的颜色与几何保持原样：当 `level=0` 且未改圆角时，`render()` 的结果与上一版逐字节一致（overlay-demo 自检同时比较）。
- **可调圆角**：`overlay_corner_radius` 可以是 `null`（跟随 `overlay_theme.default_corner_radius()`）或 `0..=25` 的自定义值；`Config::effective_overlay_corner_radius()` 解析后交给 `Overlay::set_corner_radius()`，再进入 `render_scene(..., corner_radius, ...)`。渲染器把半径钳制到 `MIN_CORNER_RADIUS..=MAX_CORNER_RADIUS`（0–25，等于 `BODY.h/2`），并让药丸底色、描边、阴影 SDF、填充条半径全部使用同一个有效值。`RenderResult.corner_radius` 记录实际取值，越界会被钳制，NaN 回退主题默认。
- 主题渲染顺序：药丸底色 → 声量填充 → 高光 → 图标背景光晕 → 状态脉冲环 → 声量光环（半径 `20.2+3.8·level`、线宽 `1.2+1.2·level`、alpha `halo·level^0.75`，始终位于药丸内且不压住波形/麦克风）→ 图标 → 文字 → 描边。`Off` 时不画填充与光环，结果与 level=0 完全相同。
- **填充条圆角修复**：填充条内缩 2 DIP、宽度 `(204-4)·level`，其自身圆角为 `min(max(corner_radius-2, 0), fill_w/2, fill_h/2)`。窄填充时右端圆角受 `fill_w/2` 限制是必要的，但这会让左端圆角比外框更“圆”，旧实现会在低音量时从药丸四角探出（耀夜 22 DIP 最明显）。现在用 `ID2D1RoundedRectangleGeometry`（药丸外轮廓）+ `PushLayer` 几何蒙版把整个填充裁切在外框内；填满或半满、0–25 任意圆角都只会在轮廓内着色，同时保留内缩 2 DIP 的圆角与右端圆帽。图层蒙版在 `PopLayer` 后显式释放，不泄漏 COM 引用。
- `render_scene(state, scale, pulse, hover, theme, corner_radius, level, level_style)` 是主入口；旧的 `render(state, scale, pulse, hover)` 保留为「原版 + 22 DIP + 零电平」的兼容包装。`RenderResult` 记录 `theme`、`corner_radius`、`level`、`level_style`，便于自检与截图核对。
- 显示：`Overlay` 创建 `WS_POPUP` + `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` 窗口；把像素复制进 top-down 32bpp DIB（负 `biHeight`），通过 `UpdateLayeredWindow(..., ULW_ALPHA)` 提交。设置 `WS_EX_TRANSPARENT` 即切换为点击穿透。
- 命中测试：`WM_NCHITTEST` 根据上次渲染像素的 alpha 判定（alpha ≥ 24 才接收鼠标），透明安全边与大部分阴影不会拦截鼠标。左键按下 → 捕获鼠标 → 移动 `SetWindowPos` → 松开时位移小于 4 px 视为点击，否则保存位置。
- 状态切换时启动 420 ms 脉冲（`pulse = sin(πt)`），16 ms 定时器逐帧重渲染；声量变化由独立的 33 ms 采样定时器驱动，经包络平滑后仅在变化超过阈值时重绘；非动画且静音时不重绘。
- DPI：`PerMonitorV2`（进程清单 + 启动 API），`scale = max(96, GetDpiForWindow)/96`；尺寸按逻辑 220×68 DIP 计算（100% = 220×68，125% = 275×85，150% = 330×102，200% = 440×136）。`WM_DPICHANGED` 时重建尺寸/字体并重新定位；多显示器下将位置限制到最近工作区。
- 定时器每约 1.8 s 重新 `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE)`，降低被其他切换前台的应用压住的机会。

### 提示音（`src/sound.rs`）

- 在内存里合成 48 kHz 单声道 16-bit WAV：40 ms 左右的软包络，基频 + 少量二次/三次谐波。静音：659 Hz → 440 Hz；开启：523 Hz → 784 Hz；失败：247 Hz → 208 Hz，音高与方向明显不同。
- `PlaySoundW(SND_MEMORY | SND_ASYNC | SND_NODEFAULT)` 异步播放；缓冲保存在 `SoundPlayer` 中直到下一次播放。音量在样本级缩放，零音量产生全静音 PCM。
- 始终播放到系统默认输出端点；没有单独的音频输出设备选择器（见限制）。提示音不通过麦克风回采，也不使用系统提示音方案。

### 快捷键（`src/hotkey.rs`）

- `RegisterHotKey(hwnd, 0x4A4D, mods | MOD_NOREPEAT, vk)`；接收 `WM_HOTKEY`。隐藏控制器窗口负责接收消息。
- 设置窗口录制快捷键时，按钮子类化（`SetWindowSubclass`）拦截 `WM_KEYDOWN / WM_SYSKEYDOWN`，用 `GetAsyncKeyState` 获取修饰键；录制开始时临时注销旧热键，避免按旧组合触发切换。
- 校验失败会显示行内提示；保存时若新组合注册失败（被别处占用），恢复旧热键并保持设置窗口打开。

### 设置窗口（`src/settings.rs` + `src/tray.rs`）

- 原生窗口 + 原生 `BUTTON` / `COMBOBOX` / `msctls_trackbar32` 控件；标题区、背景、五张卡片、标签、提示与错误行由 GDI 手工绘制，标题使用 `Microsoft YaHei UI`，与徽章的深色/三色视觉一致。
- 主消息循环只在设置窗口打开且不在录制快捷键时调用 `IsDialogMessageW`，提供 Enter（默认保存按钮）、Esc（取消）、Tab 导航；录制快捷键时跳过它，避免键被对话框管理逻辑吞掉。
- 托盘图标使用内嵌资源（应用图标 9 个尺寸；三态托盘图标各 16/20/24/32 像素），`Shell_NotifyIconW` 管理；监听 `TaskbarCreated` 以便 Explorer 重启后恢复图标。`NIM_ADD` 失败时只记录一次错误；只有 `TaskbarCreated` 才会触发重试，不再在轮询循环里每几秒刷日志。设置窗口底部同步显示原因。错误 5 且为手动启动时：若当前进程是 Low 完整性，给出安装副本 / `icacls` / `scripts\build.ps1` 指引；否则弹出「是否以管理员身份重新启动」提示。提权重启使用 `ShellExecuteExW(verb="runas")`，并读取新进程 Token 的完整性级别确认≥High；若未真正提权则终止新进程、保留当前实例并提示原因。交接前会暂时注销旧热键，避免新实例注册同组合键时冲突；如旧实例持有一个静音，会通过 `--adopt-mute` 把所有权交给新实例。目标 exe 优先选择不带 Low 标签的安装副本（`%LOCALAPPDATA%\Programs\JustMute\JustMute.exe`），否则使用当前 exe。此版本另修正了工作区 Low 标签导致“UAC 后仍是 Low 进程”的问题：`scripts\build.ps1` 会在构建后把带 Low 标签的构建产物提升为 High。
- 圆角控件：新增原生 `msctls_trackbar32` 滑杆（ID 114，`TBS_HORZ | TBS_NOTICKS`，范围 0–25，行/页步长 1/4）与「主题默认」按钮（ID 115）。滑杆的 `TBM_SETPOS`（`WM_USER`）读取位置，`WM_HSCROLL` 中更新 `SettingsDraft.overlay_corner_radius` 并重绘数值标签；主题下拉发生 `CBN_SELCHANGE` 时自动把滑杆重置到新主题默认值；取消不写配置。保存时若数值等于主题默认值则写 `null`，否则写整数覆盖值。设置窗口因此从 560×756 DIP 增高到 560×806 DIP（125% 下实测 718×1055 px）。
- 「应用」按钮与不透明度滑杆：底部新增「应用」按钮（ID 116，位于「取消」与「保存并应用」之间）。它与保存共用 `Settings::try_apply()` → `App::apply_settings()` 全流程（快捷键校验与重注册、开机自启、即时更新设备/悬浮窗、写入 `config.json`）；成功后只清除错误并消费一次「恢复默认位置」标志，不销毁窗口。「保存并应用」成功后仍 `DestroyWindow`；Enter 仍触发默认的「保存并应用」，Esc/关闭标题栏不会写入尚未应用的修改。不透明度由下拉框改为原生 `msctls_trackbar32`（复用 ID 108，范围 0–100，行/页步长 1/10，`TBS_NOTICKS`）；`WM_HSCROLL` 只更新 `SettingsDraft.overlay_opacity` 并与圆角滑杆一样重绘百分比标签，`collect_draft()` 以滑杆位置为准，只有点击「应用」或「保存并应用」才调用 `Overlay::set_opacity()`。`Config::clamped()` 与 `apply_settings()` 取消了 55% 的下限、只保留 0–100 的上限；分层窗口的 `SourceConstantAlpha` 按 0–255 计算，0 即完全透明。0% 时 `Overlay::effectively_interactive()` 为 false：`WM_NCHITTEST` 返回 `HTTRANSPARENT`，悬停/点击/拖动/右键/光标处理一并关闭，但不改写用户的点击穿透偏好，调高不透明度后自动恢复。0% 时 `App::overlay_visually_shown()` 为 false，`sync_level_timer()` 会停止 33 ms 电平定时器并释放共享采集流，恢复 >0% 时重新启动；启停分别记录日志。窗口仍保持 560×806 DIP（125% 下 718×1055 px），底部改为左侧提示 +「取消 / 应用 / 保存并应用」三按钮，原四行几何/声量说明压缩为五行，不透明度行改用与圆角一致的滑杆布局。
- 单实例：`CreateMutexW("Local\\JustMute.SingleInstance")`；后续实例通过注册窗口消息 `JustMute.ShowSettings` 发送请求（`wParam=0` 打开设置、`1` 切换静音、`2` 退出）。由于高权限实例的互斥量默认可能拒绝普通权限进程打开，第二实例还会用 `FindWindowW("JustMute.ControllerWindow")` 找到隐藏控制器窗口并直接 `PostMessage`；高权限实例通过 `ChangeWindowMessageFilterEx(..., MSGFLT_ALLOW, ...)` 放行来自低权限实例的该消息，因此跨权限的 `--toggle`、`--quit` 和唤起设置都可用。

### 资源

- `assets/app.ico`、`assets/tray-on.ico`、`assets/tray-off.ico`、`assets/tray-error.ico` 由 `assets/tools/generate_icons.py` 生成；详见 [assets/README.md](assets/README.md)。
- `build.rs` 通过 `winresource` 嵌入图标、VERSIONINFO 与 `app.manifest`（PerMonitorV2、Common Controls v6、asInvoker）。
- `Cargo.toml` 的 `[profile.release]` 开启 `opt-level = "s"`、LTO、单 codegen unit、`panic = "abort"`、strip；`.cargo/config.toml` 设置 `+crt-static`，成品不依赖 VC++ 运行库。

## 构建与测试

环境要求：

- Windows 10/11 x64；
- Rust stable（MSVC 工具链；开发时使用 rustc 1.100.1）；
- Visual Studio Build Tools（MSVC C++ 工具）和 Windows SDK（`rc.exe` 用于嵌入资源）；
- 首次构建需能访问 crates.io 下载依赖（`windows 0.62.2`、`windows-numerics 0.3.1`、`serde`、`serde_json`、`winresource`；本机已有缓存时可用 `--offline`）。

```powershell
cargo test
cargo build --release
```

或者一键构建并产出 `dist\JustMute.exe` 与 zip：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
# 同时更新本机安装副本 %LOCALAPPDATA%\Programs\JustMute\JustMute.exe：
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Install
```

`scripts\build.ps1` 会在构建后检查 `target\release\justmute.exe` 与 `dist\JustMute.exe`：如果它们因工作区继承而带有 **Low 完整性标签**，就自动执行 `icacls ... /setintegritylevel High`（在管理员 PowerShell 中运行才有效）。这一步正是解决“工作区 exe 从 PowerShell 启动后托盘不显示”的关键。普通机器上没有 Low 标签时不会改动任何 ACL。若你直接运行裸 `cargo build --release`，新 exe 可能重新继承工作区的 Low 标签；此时重新运行 `scripts\build.ps1`、手动 `icacls <exe> /setintegritylevel High`，或改用安装副本即可。

产物：

- `target\release\justmute.exe`：原始构建产物；
- `dist\JustMute.exe`：同内容重命名副本；
- `dist\JustMute-v0.1.0-win-x64.zip`：包含 exe、README、LICENSE。
- 可选的 `%LOCALAPPDATA%\Programs\JustMute\JustMute.exe`：`-Install` 时更新的安装副本（不带工作区 Low 标签，可直接从高权限 PowerShell 或资源管理器启动）。

本机实测 release exe 约 0.6 MB，`dumpbin /dependents` 仅显示系统 DLL（`d2d1`、`dwrite`、`comctl32`、`winmm`、`propsys`、`ole32` 等），无 `VCRUNTIME140` / `MSVCP`。

渲染器预览工程（`experiments/overlay-demo`）可单独生成主题/声量评审图并运行不变量自检：

```powershell
cd experiments\overlay-demo
cargo run --release -- --self-check   # 88 项 PASS
cargo run --release -- --render-preview  # 重生成 preview/ 下的原版与主题/声量总览图
```

## 验证记录

以下为本机（Windows 11 专业版 23H2，22631；125% 缩放；输入设备 `Mic (MCHOSE V9 Turbo+)` USB 耳机）实际执行结果：

### 单元测试

`cargo test`：**23 passed / 0 failed**。

- 快捷键：默认值、格式、F1–F24 无修饰键合法性、拒绝单键/修饰键/Esc、`MOD_*` 掩码、键名显示；
- 配置：默认值、范围钳制、JSON 往返、BOM 兼容由加载路径覆盖；新增主题/声量字段的稳定 JSON key、旧配置缺字段回退（`midnight` + `both`）；不透明度 `0 / 1 / 54 / 65 / 100` 原样保留、`101 / 255` 钳制到 100、`0` 的 JSON 往返与旧版 `65` 配置兼容；
- 提示音：WAV/Riff/PCM 结构、数据长度、峰值存在且不削波、三态互不相同、音量缩放与零音量静音；
- 声量：`input_level_from_peak` 的上下界、NaN/负数/超量程、单调性与典型语音/底噪分界；
- 圆角/配置：`overlay_corner_radius` 缺省时跟随主题（曜夜 22 / 晴空·极光 12）、自定义覆盖优先、超范围钳制到 25、旧版配置自动回退主题默认、JSON 往返；
- 渲染辅助：状态元数据、圆角 SDF、阴影安全边透明、三套主题目录/默认半径/亮度断言、四种声量模式语义。

`experiments/overlay-demo --self-check`：**88 项全部 PASS**，覆盖：三套主题 × 三态在 2× 下的预乘 alpha/最外圈透明/尺寸；每种主题的 `Off` 与静音基线逐字节相同、level 0.9 明显改变画面、光环/填充/两者互不相同、0.25→1.0 填充区平均 alpha 增长；圆角 0/6/12/22/25 的元数据与可见差异、越界钳制与 NaN 回退；**填充条外轮廓回归**——3 主题 × 5 半径 × 4 音量（共 60 组）逐像素检查外框外与无填充基线逐字节一致，且每组填充都在框内实际改变画面。另有 10 项集成测试 + 5 项渲染器单测通过。

### 真实音频端点与 CLI

用独立的只读 Core Audio 探针（`experiments/audio-probe`，绝不调用 `SetMute`）在每次操作后读取端点状态：

| 操作 | 探针读取结果 |
|---|---|
| 启动后初始状态 | `UNMUTED (BOOL(0))` |
| `JustMute.exe --toggle` | `MUTED (BOOL(1))` |
| 再次 `--toggle` | `UNMUTED (BOOL(0))` |
| 再静音后 `--quit`（退出恢复默认开） | 进程退出，端点恢复 `UNMUTED (BOOL(0))` |
| 应用运行中设置窗口保持打开 + `--quit` | 设置窗口关闭，进程退出，端点恢复 |

同时日志确认：全局快捷键 `Ctrl+Alt+M` 注册成功；`PlaySoundW` 提示音播放没有失败告警；`--toggle` / `--quit` 通过单实例广播正确送达正在运行的实例。

### 应用按钮与 0–100% 不透明度（本轮新增）

使用 [Win32 消息自动化（开发期 QA 脚本）](scripts/qa/apply-opacity-test.ps1) 驱动真实设置窗口，并用桌面抓帧验证真实分层悬浮窗（不是渲染器预览）；**43 项检查全部 PASS**：

- 设置窗口底部出现「应用」按钮（ID 116）。点击前通过 `TBM_SETPOS` + `WM_HSCROLL` 把不透明度设为 35%、圆角设为 7 DIP：设置窗口内的数值标签立即显示 `35%` 与 `7 DIP`，但 `config.json` 逐字节未变，悬浮窗桌面抓帧与基线平均绝对差为 `0.000`——确认滑杆只是草稿。
- 点击「应用」后设置窗口**保持打开**；`config.json` 与日志更新为 `opacity=35`、`corner_radius=7`，悬浮窗立即变化（与 65% 基线桌面抓帧平均绝对差 `41.25/255`）。再次点击「应用」可依次验证 0%、100% 并恢复 65% / 13 DIP；每次窗口都保持打开。
- 滑杆经 `TBM_GETRANGEMIN/MAX` 回读为 **0–100**；`0` 被接受并写入配置。100% 时内部区域平均亮度 `72.9`（实心徽章），0% 时为 `248.0`（只剩背后的设置窗口背景，基线 65% 为 `134.2`）；0% 连续两次抓帧平均绝对差 `0.000`，没有残影或淡出。
- 0% 时悬浮窗窗口仍存在且 `IsWindowVisible=true`，`WM_NCHITTEST` 返回 `HTTRANSPARENT (-1)`，35% / 65% / 100% 时返回 `HTCLIENT (1)`；`WS_EX_TRANSPARENT` 位始终为 0，说明自动穿透没有改写用户的点击穿透偏好，恢复 >0% 后立即恢复交互。
- 用 0% 与 100% 的真实桌面抓帧核对中间值：在悬浮窗内部区域逐像素比较，`C65 ≈ 0.65×C100 + 0.35×C0`，平均绝对残差 `0.31/255`、最大 `1.2`，确认 65% 确实是 65% 合成。
- 「取消」语义：在已应用 65% 后把滑杆设为 80% 但不点应用，再点「取消」→ 窗口关闭、配置仍为 65%；重新打开滑杆回显 65%。「保存并应用」仍会关闭窗口并保存；再次运行 exe 可重新打开设置。最终配置还原本轮前的 **曜夜 / 13 DIP / 65% / 位置 (1153,1050) / 点击穿透关**，未改动麦克风静音状态。
- 0% Apply 的日志新增 `opacity=0`，并出现「声量采样已停止，已释放共享采集流」；调到 100% 后出现「声量采样已启动（共享采集流，仅读取端点峰值）」，之后 65% 保持运行。这与 `level_timer_wanted()` 的 `overlay_visually_shown()` 条件一致。
- `docs/screenshots/settings-live.png` 与 `settings-muted.png` 已按新布局重拍（718×1055 px，含不透明度滑杆、实时百分比与底部三按钮），原主题/圆角渲染预览图无需改动。

### 声量可视化、主题与圆角

使用 [Win32 消息自动化（开发期 QA 脚本）](scripts/qa/appearance-test.ps1) 操作真实设置窗口并核对配置：

- 主题下拉 3 项（曜夜（原版）/ 晴空（清亮浅色）/ 极光（清亮深色））、声量下拉 4 项（关闭 / 光环 / 背景填充 / 光环 + 填充）；通过设置保存 `daylight` / `aurora` / `off` / `both` 后，`config.json` 与日志均一致，取消不写配置。
- 实际分层窗口切到 **晴空** 与 **极光** 后，125% DPI 截图均为 275×85 px、12 px 小圆角；设置窗口 718×1055 px（560×806 DIP）；三态颜色、图标、文字与阴影无裁切。`docs/screenshots/` 里的 `badge-themes.png`、`badge-themes-light.png`、`badge-levels.png`、`badge-level-modes.png`、`badge-radii.png` 都由 Direct2D 渲染器按 2× 直接输出。
- **可调圆角（真实设置窗口）**：旧配置（晴空、无 `overlay_corner_radius`）启动日志显示 `corner_radius=12`，滑杆回显 `12 DIP`。通过真实组合框/滑杆/按钮消息验证：切换到曜夜后滑杆自动从 12 → 22，保存为 `null`；拖动滑杆到 5 DIP 并保存后配置写 `"overlay_corner_radius": 5`、日志 `corner_radius=5`，实际分层窗口截图的 275×85 画面四角变为 5 DIP 小圆角；点「主题默认」后滑杆 5 → 22、配置回到 `null`；在极光自定义 7 DIP 后保存为 7，随后切到晴空时滑杆 7 → 12、配置回到 `null`。另外把滑杆拖到 9 DIP 并在保存前截屏，右侧数值标签即时显示 `9 DIP`（无需保存即可预览数值），保存后日志 `corner_radius=9`；该轮结束时为晴空主题默认 12 DIP（之后用户自行调整为曜夜、13 DIP、65%，本轮原样保留）。
- **填充条外轮廓回归**：`overlay-demo --self-check` 的 3 主题 × 5 半径 × 4 音量共 60 组检查全部 `outside-pixel violations=0`，且每组都确认填充在框内生效；另用 2× 直接渲染检查曜夜 22 DIP（level 0.08/0.16）与 25 DIP（level 0.12）的窄填充：左端被裁切为与外框一致的弧线、右端保持圆帽，不再探出四角。
- **采集流生命周期（上一轮）**：该轮发布构建启动（晴空 + both）后，独立只读探针在 1.5 s 内读到端点峰值（max 约 0.020）；在设置中把声量改为「关闭」后，探针连续 15 个采样全为 0.00000（说明 JustMute 已释放共享采集流，并非只是不绘制）；改回「光环 + 填充」后再次读到非零峰值（max 约 0.015）。随后 `--toggle` 切到静音时探针 15 个采样全为 0.00000，切回开启后恢复非零读数。这验证了采集流随「麦克风开启 + 悬浮窗可见 + 可视化未关闭」按需启停，静音/隐藏/关闭时不会残留占用。本轮新增的 0% 不透明度同样使 `sync_level_timer()` 停止定时器并释放采集流，由日志记录核对。
- 对真实桌面抓帧做差分：原始输入峰值约 0.02 时，差异集中在悬浮窗图标区及左侧背景填充区；把差分放大后可清楚看到新增的图标光环与进度填充。另用未进入发布代码的临时 QA 电平注入（0.70）在真实 `UpdateLayeredWindow` 窗口上分别验证晴空/极光的「光环 + 填充」、PrintWindow 与桌面截图，确认不是仅预览图生效；该注入钩子已从最终源码移除。
- 旧配置兼容：直接从上一版本配置（无新字段）启动，日志显示 `theme=midnight level_visualization=both`；设置窗口正确回显「曜夜（原版）」「光环 + 填充」，风格保持原版。`config::tests::older_config_without_theme_fields_gets_new_defaults` 覆盖同一逻辑。

### 设置窗口与消息路径（Win32 消息级自动化）

以下为前几轮的控件/消息覆盖记录；不透明度在本轮已由下拉框改为 0–100% 滑杆并新增「应用」按钮，相关最新覆盖见上一节的 `apply-opacity-test.ps1`。

使用 [Win32 消息自动化（开发期 QA 脚本）](scripts/qa/ui-test.ps1) 对真实运行的窗口和控件执行（非系统级输入注入）：

- 点击快捷键按钮 → 进入录制（按钮文字变为「请按下新的快捷键…」）→ 发 Esc → 取消并恢复显示 `Ctrl + Alt + M`；日志出现「进入快捷键录制模式 / 快捷键已恢复」。
- 设置窗口打开时投递 Tab / Esc：焦点从窗口本身移动到快捷键按钮、再到下一个控件；Esc 关闭窗口，验证了 `IsDialogMessageW` 的 Tab/Esc 路径。
- 设置窗口打开时向控件投递 Enter：默认「保存并应用」按钮被触发，窗口关闭并生成 `config.json`，验证 Enter 保存路径。
- 取消提示音、勾选点击穿透、把音量改为 80%、不透明度改为 85% → 点击保存 → 窗口销毁、`config.json` 写入一致；悬浮窗 `WS_EX_TRANSPARENT`（0x20）位置置位。
- 再次启动第二个进程 → 已有实例唤起设置窗口（单实例与前台逻辑生效）；控件回显已保存的提示音关 / 点击穿透开 / 音量索引 2 / 不透明度索引 2；点击取消后窗口关闭且配置文件逐字节未变。
- `WM_HOTKEY`（ID 0x4A4D）消息 → 麦克风静音，日志记录来源 `hotkey`；托盘左键消息 → 恢复，日志记录来源 `tray icon`。
- 点击穿透开启时向悬浮窗投递左键消息 → 不产生切换、不改变端点；点击穿透关闭后再次点击 → 正常切换，日志记录来源 `overlay`，真实端点变 `MUTED`。
- 退出后验证恢复：从 `MUTED` 回到 `UNMUTED`。
- 固定不存在的设备 ID 启动 → 徽章显示「麦克风不可用 / 请检查输入设备」，设置窗口显示「已固定的麦克风（当前不可用）」，退出正常。
- 配置文件写入 `overlay_x=120, overlay_y=140` 并以 BOM 保存 → 正常解析，悬浮窗位于物理坐标 `(120,140)`、尺寸 275×85；在设置中点击「恢复默认位置」并保存 → 配置坐标清空，悬浮窗回到 `(2260,1260)` 默认位置。
- 在配置中启用 `start_on_login` 启动 → `HKCU\...\Run\JustMute` 写入 `"<exe>" --autostart`；关闭后再次启动 → 该 Run 值被删除。
- 通过消息打开托盘菜单 → 窗口类 `#32768` 存在，`GetMenuItemCount` = 11，`GetMenuStringW` 确认全部项目（状态行、静音/恢复快捷键、四个开关、设置…、退出 JustMute）与分隔符齐全；发送 Esc 可正常关闭，进程保持响应。

### 视觉检查

- 125% DPI 下实际运行并截取自己的窗口（`PrintWindow` 与桌面抓帧，`docs/screenshots/`）：设置窗口 718×1055 px、悬浮窗 275×85 px 无裁切；三态徽章颜色、图标、中文与阴影正常。100% DIP 对应设计尺寸 560×806 与 220×68；渲染器另在 1.0 / 1.25 / 1.5 / 2.0 四档 DPI 下通过了预览自检（`experiments/overlay-demo`）。
- `docs/screenshots/badge-states.png` 是原版曜夜的三态；`badge-themes.png` / `badge-themes-light.png` 比较深、浅背景下三套主题的三态；`badge-levels.png` 展示 0 / 约 0.5 / 1.0 三档音量（三行依次为曜夜、晴空、极光）；`badge-level-modes.png` 对比关闭/仅光环/仅填充/两者；`badge-radii.png` 在音量 0.55 下对比 0 / 12 / 22 / 25 DIP 圆角。`overlay-daylight-live-desktop.png` 是 65% 不透明度下晴空主题在真实桌面上的抓帧。`settings-live.png` / `settings-muted.png` 是本轮按新布局（不透明度滑杆、三按钮）重拍的 718×1055 px 设置窗口。

### 托盘权限与提权交接

`NIM_ADD` 返回错误 5 的问题在本机有两层原因，均做了实测与回归：

- **工作区文件带 Low 完整性标签**：`icacls target\release\justmute.exe` 显示 `Mandatory Label\Low Mandatory Level`。在管理员/High 的 PowerShell 中启动它，得到的进程是 Low（0x1000）；`explorer.exe` 是 High（0x3000）。日志出现一次 `Shell_NotifyIconW(NIM_ADD) 失败（错误 5）；不再自动重试`，并出现 Low 完整性指引；连续等待 6 秒以上无重复重试日志。
- **从 Low 进程提权不生效**：实测从该 Low 进程调用 `ShellExecuteExW("runas")`（无论目标为工作区 exe 还是安装副本），新进程仍是 Low（0x1000），所以“点「是」走 UAC”在这条路径上不能解决托盘问题。现在遇到 Low 完整性时程序不再承诺提权，而是直接给出安装副本和 `icacls` 指引；若非 Low 的权限不匹配走提权，程序会检查新进程 Token 完整性（必须 ≥High），否则终止新进程并保留当前实例。
- **修复标签后从 `target\release\justmute.exe` 启动**：执行 `icacls target\release\justmute.exe /setintegritylevel High` 后，从高完整性 PowerShell 启动得到的进程为 High（0x3000）；日志出现 `托盘图标已添加`、无错误 5；`HKCU\Control Panel\NotifyIconSettings` 中出现指向 `target\release\justmute.exe` 的托盘记录。`scripts\build.ps1` 现在会自动完成这一标签修复，并用 `-Install` 更新安装副本。
- **安装副本**：`%LOCALAPPDATA%\Programs\JustMute\JustMute.exe` 没有 Low 标签；从高完整性上下文启动为 High（0x3000），日志同样显示 `托盘图标已添加`，托盘注册成功。
- **跨权限命令行与单实例**：高权限实例运行期间，从工作区以低权限运行 `justmute.exe --toggle`，高权限实例成功切换静音（日志来源 `cli`，两次切换回到原状态）；关闭设置窗口后用低权限再次运行 `justmute.exe`，高权限实例的 `JustMute 设置` 窗口重新出现，始终只有一个 JustMute 进程。
- **配置迁移**：在 `%LOCALAPPDATA%\JustMute\config.json` 放入一份较新的有效配置（仅用于测试，修改了不透明度），从高完整性实例启动后日志出现 `已从旧位置迁移配置：... -> %APPDATA%\JustMute\config.json`，主配置更新为较新值；随后已恢复用户原配置（不透明度 65%）。

排查过程中也验证了：使用未修复 Low 标签的工作区 exe 时，`explorer.exe` 无法执行放在工作区（带 Low 标签）的 `.bat` 辅助脚本，所以没有采用“让 Explorer 启动工作区脚本”的绕行方案。

### 未通过真实输入验证的部分

本会话的桌面控制授权请求超时，无法做系统级鼠标/键盘注入。因此以下**真实输入手感**未做真人级回归：

- 物理键盘按下全局快捷键（但 `RegisterHotKey` 注册成功、`WM_HOTKEY` 处理分支和端点结果均已验证）；
- 连续拖动悬浮窗的实时手感与跨多显示器拖动（位置恢复、边界钳制与重置位置已验证）；
- 用真实鼠标点选托盘右键菜单项（菜单弹窗、项目、数量与 Esc 关闭已验证；各命令的业务逻辑通过设置窗口保存与消息分支验证）；
- 非 Low 权限不匹配时点击「是」经 UAC 提权的完整路径未做真人级回归（本机已验证：从 Low 进程调用 `runas` 重启后仍可能是 Low，因此程序改为在 Low 情况下直接给出指引；高完整性实例的托盘注册与跨权限通信已分别验证）。
- 真人对着耳机持续讲话的声量手感未做长时间主观回归；前一轮通过端点峰值探针（真实底噪/偶发输入峰值约 0.02）、临时注入电平的真实窗口截图、渲染器声量曲线和 88 项自检验证了链路与显示。
- 本轮的「应用」按钮、不透明度滑杆由 Win32 消息驱动（`BM_CLICK`、`TBM_SETPOS` + `WM_HSCROLL`），并用真实桌面抓帧核对结果；**没有用物理鼠标实际拖动滑杆或点击按钮**。操作手感（拖动步进、点击响应）建议亲手确认。

建议首次使用时亲手按一次快捷键、拖一下徽章并右键托盘菜单确认手感。发现快捷键冲突时直接在设置中改键。

## 已知限制与注意事项

1. **端点静音最终取决于声卡/耳机驱动**。不同 USB 耳机、3.5mm 声卡、蓝牙 HFP、会议摄像头对 `IAudioEndpointVolume::SetMute` 的实现不一致；有些设备在驱动层忽略端点静音，有些蓝牙耳机只响应硬件静音键。本机 USB 耳机（MCHOSE V9 Turbo+）实测有效；其他设备请在目标会议软件中实际测试。如果端点静音对你的耳机无效，备选是硬件/厂商静音或虚拟麦克风方案，而不是依赖本工具的状态显示。
2. **会议软件自己的麦克风图标不会跟随端点静音**。它看到的是应用层状态；只要它使用同一采集端点，实际收到的已是静音后的音频。若它使用另一只麦克风，请在设置中固定那只麦克风，否则静音不会作用于它。
3. **不是所有应用都能被端点静音覆盖**：使用独占模式采集、直接访问驱动、或采用特殊音频路径的应用可能绕过端点静音；对「保证绝对不出声」有强需求的场景，请使用硬件静音开关或虚拟麦克风方案。
4. **始终置顶的边界**：无法覆盖独占全屏（DirectX exclusive fullscreen）、UAC 安全桌面和锁屏界面；普通窗口、无边框全屏的会议/浏览器窗口通常可以覆盖。其他置顶窗口可能短暂压住徽章，程序每约 1.8 s 重新置顶一次。
5. **轮询同步延迟**：外部改变（耳机线控、系统设置）最长约 450 ms 后反映到徽章；本工具的切换通过即时回读，不受此延迟影响。
6. **提示音只输出到系统默认输出设备**，没有输出设备选择器；如果会议期间切换默认输出，提示音会跟随。提示音默认音量较克制，可在设置中调高到 100% 或关闭。
7. **强制杀进程**（任务管理器结束进程、崩溃）不会执行退出恢复；麦克风可能保持静音。正常退出（托盘退出、`--quit`、Windows 注销/关机消息）会按设置恢复。
8. **仅 Windows x64 构建与测试**。没有 macOS/Linux 版本，也没有 MSI 安装器、自动更新或代码签名；未签名 exe 可能触发 SmartScreen。
9. 录制快捷键时不允许普通单键/仅修饰键，要求至少一个修饰键或 F1–F24；这是为了避免全局吞掉正常打字。
10. 本工具默认以普通用户（asInvoker）启动，平常不需要管理员权限。但如果任务栏（`explorer.exe`）的完整性级别高于 JustMute，Windows 会拒绝托盘图标注册。在这台机器上，工作区文件还继承了 **Low 完整性标签**，从 PowerShell 启动 `target\release\justmute.exe` 会得到 Low 进程；即使同意 UAC，对带 Low 标签的 exe 做提权重启也可能仍是 Low 进程。解决方式是使用无 Low 标签的安装副本 `%LOCALAPPDATA%\Programs\JustMute\JustMute.exe`，或在管理员 PowerShell 执行 `icacls "<exe>" /setintegritylevel High` 后再启动（`scripts\build.ps1` 会自动修复构建产物标签，`-Install` 会更新安装副本）。若以后重新用裸 `cargo build` 覆盖了 exe，它可能重新继承工作区的 Low 标签，托盘问题会再次出现——此时重新运行 `scripts\build.ps1` 或使用安装副本即可。
11. **声量可视化需要一条共享采集流**：Windows 采集端点峰值表在没有任何采集流时不更新；JustMute 仅在「麦克风开启 + 悬浮窗显示且不透明度 >0% + 声量可视化未关闭」时开流。它不会独占设备，也不读取/保存样本，但系统可能显示麦克风使用中指示；如果其他程序以**独占模式**占用了麦克风，或驱动不提供峰值表，启动采集流可能失败，此时只写一条警告日志，徽章不显示声量，静音与其余功能不受影响。静音、隐藏悬浮窗、不透明度设为 0%、关闭可视化都会立即释放该流；强杀进程时由系统回收。
12. **声量显示不是“会议软件声音电平”**：它读的是系统采集端点的输入峰值，与会议软件是否正在录音无关，也不能反映对方是否听到你（静音状态本身由 Windows 实际 `GetMute` 决定）。光环/填充的幅度还取决于耳机麦克风增益和你在系统里设置的输入音量；底噪被刻意压在约 `-42 dBFS` 以下不显示。不同设备上请以「说话时明显、安静时回落」为准；当前没有单独的灵敏度滑杆。

## 目录结构

```text
justmute/
├─ Cargo.toml / Cargo.lock / build.rs / app.manifest
├─ .cargo/config.toml           # +crt-static 静态链接 CRT
├─ src/
│  ├─ main.rs                   # 入口、单实例、CLI、COM 初始化
│  ├─ app.rs                    # 控制器窗口、消息循环、状态机、托盘菜单
│  ├─ audio.rs                  # Core Audio 采集端点控制、轮询同步、按需共享采集流峰值
│  ├─ overlay.rs                # 分层置顶悬浮窗、命中测试、拖动、动画
│  ├─ render.rs                 # Direct2D/DirectWrite/WIC 徽章渲染器（三主题 + 声量光环/填充）
│  ├─ hotkey.rs                 # 快捷键模型、校验、寄存器与格式
│  ├─ sound.rs                  # 合成 WAV 提示音与播放
│  ├─ tray.rs                   # Shell_NotifyIconW、托盘图标/提示/气泡
│  ├─ settings.rs               # 原生设置窗口与控件
│  ├─ config.rs                 # JSON 配置、路径回退、开机自启注册表
│  ├─ logging.rs                # 本地日志
│  └─ winutil.rs                # Win32 小工具（DPI、显示器、宽字符串等）
├─ assets/                      # 应用/托盘图标、生成脚本、预览
├─ docs/screenshots/            # README 截图
├─ scripts/build.ps1            # 测试、release 构建、dist 与 zip
├─ scripts/qa/                  # 开发期窗口截图 / 消息级冒烟测试 / 外观与声量设置测试脚本
├─ dist/                        # 最终可执行文件与压缩包（构建生成）
└─ experiments/                 # 开发期音频探针与渲染原型（独立小工程，不参与主程序构建）
```

`experiments/` 里的两个小工程是开发期的验证原型：`audio-probe` 用于只读检查 Core Audio 端点与 `SetMute`/`GetMute` 签名；`overlay-demo` 用于徽章渲染器与 `UpdateLayeredWindow` 的独立预览、DPI/脉冲/性能验证。主程序不依赖它们。

## License

[MIT](LICENSE)
