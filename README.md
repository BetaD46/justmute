# JustMute

> 一键静音，随时开口。

JustMute 是一个用 **Rust + 原生 Win32** 编写的 Windows 麦克风快捷静音工具：按下全局快捷键（默认 `Ctrl+Alt+M`）即可在系统采集端点静音 / 恢复麦克风，始终置顶的悬浮徽章显示真实状态。

发布版是约 0.6 MB 的单文件，不依赖 Electron、WebView、Python 或后台服务；不联网、不录音、不上传音频。

<img src="docs/screenshots/badge-states.png" width="720" alt="JustMute 悬浮徽章三态：已静音、麦克风开启、麦克风不可用">

## 下载

从 [GitHub Releases](https://github.com/BetaD46/justmute/releases/latest) 下载 Windows x64 压缩包（`JustMute-v*-win-x64.zip`），解压后运行 `JustMute.exe`。支持 Windows 10/11 x64。

首次启动会打开设置窗口并显示悬浮徽章；若托盘图标未出现，见[故障排查](docs/troubleshooting.md)。程序未签名，SmartScreen 可能提示未知发布者。

## 快速上手

1. 在「设置 → 麦克风 → 控制的输入设备」确认要控制的设备（默认跟随 Windows 默认通信麦克风）。
2. 按 `Ctrl+Alt+M` 切换静音；也可以单击托盘图标，或左键单击悬浮徽章。
3. 拖动徽章可调整位置；右键徽章或托盘图标可打开菜单。
4. 退出：右键托盘 →「退出 JustMute」，或运行 `JustMute.exe --quit`（默认会恢复由 JustMute 造成的静音）。

完整操作、设置项和外观选项见[使用说明](docs/usage.md)。

## 功能概览

- **系统端点静音**：通过 Core Audio 的 `SetMute` / `GetMute` 控制输入端点，实时回读并定期同步外部变化。
- **悬浮徽章**：始终置顶的原生 Direct2D 徽章，显示静音状态，并可用光环 / 背景填充实时反映麦克风音量。
- **外观可调**：三套主题（曜夜 / 晴空 / 极光）、0–25 DIP 圆角、0–100% 不透明度。
- **托盘与设置**：全局快捷键录制、输入设备选择、提示音、开机自启、单实例和配置持久化。
- **低占用**：单个约 0.6 MB 的 exe，静态链接 CRT，无需额外运行时。

## 文档

| 文档 | 内容 |
|---|---|
| [使用说明](docs/usage.md) | 悬浮徽章、声量可视化、主题、圆角、不透明度、快捷键、托盘与设置窗口 |
| [配置与命令行](docs/configuration.md) | `config.json` 字段、默认值和命令行参数 |
| [故障排查与已知限制](docs/troubleshooting.md) | 托盘权限、设备兼容性及其他注意事项 |
| [开发与实现](docs/development.md) | 构建、测试、目录结构、音频与渲染实现 |
| [验证记录](docs/verification.md) | 0.1.0 的测试与实机验证摘要 |

## 从源码构建

环境：Windows 10/11 x64、Rust stable（MSVC 工具链）、Visual Studio Build Tools 与 Windows SDK。需要能访问 crates.io。

```powershell
cargo test
powershell -ExecutionPolicy Bypass -File scripts\build.ps1
```

产物位于 `dist\`。更详细的依赖、产物说明和验证命令见[开发与实现](docs/development.md)。

## 许可

[MIT](LICENSE)
