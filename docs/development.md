# 开发与实现

[返回 README](../README.md)

## 构建与测试

环境要求：

- Windows 10/11 x64；
- Rust stable（MSVC 工具链；开发环境为 rustc 1.100.1）；
- Visual Studio Build Tools（MSVC C++ 工具）和 Windows SDK（`rc.exe`）；
- 首次构建需能访问 crates.io。核心依赖为 `windows 0.62.2`、`windows-numerics 0.3.1`、`serde`、`serde_json` 和 `winresource`。

```powershell
cargo test
cargo build --release
```

或一键测试、构建并打包。重新构建前请先退出正在运行的 JustMute，否则 `dist\JustMute.exe` 会被占用。

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
# 同时更新本机安装副本 %LOCALAPPDATA%\Programs\JustMute\JustMute.exe：
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Install
```

产物：

- `target\release\justmute.exe`：原始构建产物；
- `dist\JustMute.exe`：同内容的重命名副本；
- `dist\JustMute-v<version>-win-x64.zip`：包含 exe、README、LICENSE 和 `docs/`；
- `%LOCALAPPDATA%\Programs\JustMute\JustMute.exe`（可选）：`-Install` 更新的安装副本。

`scripts\build.ps1` 会运行测试和 release 构建，并在构建后检查 exe 的 Low 完整性标签，必要时用 `icacls` 提升到 High；普通环境不会修改 ACL。若当前用户无法修改标签，会给出警告。release 配置启用 `opt-level = "s"`、LTO、单 codegen unit、`panic = "abort"` 和 strip；`.cargo/config.toml` 启用 `+crt-static`。成品约 0.6 MB，只依赖系统 DLL，不需要 VC++ 运行库。

`scripts/qa/` 是开发期 Win32 消息级 QA 脚本；`experiments/overlay-demo` 可独立运行渲染自检并生成预览：

```powershell
cd experiments\overlay-demo
cargo run --release -- --self-check
cargo run --release -- --render-preview
```

## 目录结构

```text
justmute/
├─ Cargo.toml / Cargo.lock / build.rs / app.manifest
├─ .cargo/config.toml
├─ src/
│  ├─ main.rs      入口、单实例、CLI、COM 初始化
│  ├─ app.rs       控制器窗口、消息循环、状态机、托盘菜单
│  ├─ audio.rs     Core Audio 端点控制、轮询同步、按需采集流峰值
│  ├─ overlay.rs   分层置顶悬浮窗、拖动、动画
│  ├─ render.rs    Direct2D / DirectWrite / WIC 徽章渲染器
│  ├─ hotkey.rs    快捷键模型、校验、注册与格式化
│  ├─ sound.rs     合成 WAV 提示音与播放
│  ├─ tray.rs      Shell_NotifyIconW、托盘图标与提示
│  ├─ settings.rs  原生设置窗口与控件
│  ├─ config.rs    JSON 配置、路径回退、开机自启
│  ├─ logging.rs   本地日志
│  └─ winutil.rs   DPI、显示器、宽字符串等工具
├─ assets/         应用 / 托盘图标、生成脚本、预览
├─ docs/           使用、配置、排障、开发文档和截图
├─ scripts/        build.ps1 与 QA 脚本
├─ experiments/    音频探针与浮窗渲染原型（独立小工程）
└─ dist/           构建产物（已被 .gitignore 忽略）
```

`experiments/` 中的两个工程不参与主程序构建：`audio-probe` 用于只读检查 Core Audio 端点和调用签名，`overlay-demo` 用于徽章渲染器与窗口效果验证。

## 实现概要

整个程序只有一个 UI 线程，没有后台工作线程：COM 以 MTA 初始化，Direct2D 使用单线程工厂，定时器都在 UI 消息循环中处理。

### 音频

- 默认目标为 `eCapture` + `eCommunications` 端点，失败时回退到 `eConsole`；固定设备 ID 使用 `GetDevice` 并检查活动状态。
- 通过 `IAudioEndpointVolume::SetMute` 设置并立即用 `GetMute` 回读；不一致则视为失败。每 450 ms 轮询静音状态和当前设备，同步外部变化与设备切换。
- 只有本工具成功造成的静音才记录所有权，并在正常退出或设备切换时恢复。
- 声量采样仅在需要时以共享模式打开 200 ms 缓冲的采集流，只调用 `IAudioMeterInformation::GetPeakValue`，不调用 `GetBuffer`；条件不再满足时立即释放。

### 徽章与渲染

- `BadgeRenderer` 使用 Direct2D 1.0 在 WIC 32bpp PBGRA 位图上绘制药丸、玻璃高光、麦克风图标和文字，再以圆角 SDF 绘制阴影。DirectWrite 使用 Microsoft YaHei UI 和灰度抗锯齿；输出为预乘 BGRA、top-down、无行填充。
- `render_scene(state, scale, pulse, hover, theme, corner_radius, level, level_style)` 是主入口；旧的 `render(state, scale, pulse, hover)` 保留为原版主题、22 DIP 圆角、零电平的兼容包装。`RenderResult` 记录主题、圆角、电平和模式，供自检使用。
- 填充条被几何图层裁切在药丸外轮廓内，内缩 2 DIP，并使用与当前圆角匹配的内圆角。
- `Overlay` 创建 `WS_POPUP` + `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE` 窗口，通过 `UpdateLayeredWindow(..., ULW_ALPHA)` 提交像素。命中测试按像素 alpha（`>= 24`）判定，支持拖动、点击切换、位置保存和 420 ms 切换脉冲。
- DPI 使用 PerMonitorV2，逻辑尺寸 220×68 DIP，按窗口 DPI 缩放；`WM_DPICHANGED` 时重建尺寸与字体。定时器每约 1.8 s 重新置顶，`WS_EX_TRANSPARENT` 控制点击穿透。

### 设置、托盘与单实例

- 设置窗口使用原生 `BUTTON` / `COMBOBOX` / `msctls_trackbar32` 控件和 GDI 卡片，支持 `IsDialogMessageW` 的 Enter / Esc / Tab 导航；录制快捷键时跳过对话框管理。
- 三态托盘图标通过 `Shell_NotifyIconW` 注册，菜单提供状态行、静音切换、悬浮窗、点击穿透、提示音、自启动、设置和退出。程序监听 `TaskbarCreated`，`NIM_ADD` 失败时只记录一次并显示原因；权限处理见[故障排查](troubleshooting.md#托盘图标看不到)。
- 单实例使用 `Local\JustMute.SingleInstance` 互斥量；后续实例通过注册窗口消息通信。高权限实例跨权限接收消息时使用 `FindWindowW` 和 `ChangeWindowMessageFilterEx`。
- 配置支持跨目录选取最新有效文件，并在启动时迁移；开机自启动写入当前用户的 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`。

### 快捷键与提示音

- `RegisterHotKey` 使用 `MOD_NOREPEAT` 注册全局快捷键；录制时通过 `SetWindowSubclass` 拦截键盘消息并用 `GetAsyncKeyState` 获取修饰键，期间临时注销旧热键。新组合注册失败会回滚。
- 提示音在内存中合成 48 kHz、单声道、16-bit PCM：静音为 659→440 Hz，开启为 523→784 Hz，失败为 247→208 Hz，通过 `PlaySoundW(SND_MEMORY | SND_ASYNC | SND_NODEFAULT)` 播放，缓冲保留到下一次播放。

### 资源与打包

- `assets/app.ico` 与三态托盘图标由 `assets/tools/generate_icons.py` 生成，细节见 [assets/README.md](../assets/README.md)。
- `build.rs` 通过 `winresource` 嵌入图标、VERSIONINFO 和 `app.manifest`；清单声明 PerMonitorV2、Common Controls v6 和 `asInvoker`。
- 版本号来自 `Cargo.toml`，当前为 `0.1.0`。

测试范围与结果见[验证记录](verification.md)。
