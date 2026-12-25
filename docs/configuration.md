# 配置与命令行

[返回 README](../README.md)

## 配置文件

配置保存在 `%APPDATA%\JustMute\config.json`。该目录不可写时，会依次尝试 `%LOCALAPPDATA%\JustMute`、`%TEMP%\JustMute`、exe 同目录的 `JustMuteData`。日志文件为同目录下的 `justmute.log`，超过约 1.5 MB 会轮转为 `justmute.old.log`。配置文件接受 UTF-8 BOM。

启动时会查看主目录、备用目录和 exe 同目录的配置，选择修改时间最新的有效配置，必要时迁移到主目录。无法解析的配置会备份为 `config.invalid.json` 并使用默认值。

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
| `mute_device` | `null` 跟随默认通信麦克风；字符串为固定的采集端点 ID |
| `overlay_enabled` | 是否显示悬浮徽章 |
| `overlay_click_through` | 是否点击穿透 |
| `overlay_x`, `overlay_y` | 徽章左上角的物理像素坐标；`null` 为默认右下角 |
| `overlay_opacity` | 0–100，百分比；`0` 完全透明并自动鼠标穿透，`100` 完全不透明 |
| `overlay_theme` | `midnight` 曜夜 / `daylight` 晴空 / `aurora` 极光 |
| `overlay_corner_radius` | 圆角 DIP，`0`–`25`；`null` 跟随主题默认（22 / 12 / 12）。等于当前主题默认值时保存为 `null` |
| `overlay_level_visualization` | `off` / `halo` / `fill` / `both` |
| `cues_enabled`, `cue_volume` | 提示音开关与音量（0–100） |
| `start_on_login` | 开机自启动偏好 |
| `restore_on_exit` | 退出时是否恢复由 JustMute 造成的静音 |

无效或缺失的字段回退默认值。旧配置缺少 `overlay_theme` / `overlay_corner_radius` / `overlay_level_visualization` 时分别回退到 `midnight` / 主题默认 / `both`；已经在用晴空或极光、但没有圆角字段的配置会使用对应主题的 12 DIP 默认值。旧版本 55–100 的不透明度以及 0–54 的新值都会保留。一般建议通过设置窗口修改配置。

## 命令行

命令行参数作用于**已运行的实例**；没有运行中的实例时，`--toggle` 与 `--quit` 会直接退出（只写一条日志），不会启动 GUI。

| 命令 | 作用 |
|---|---|
| `JustMute.exe` | 启动；已有实例时唤起它的设置窗口 |
| `JustMute.exe --toggle` | 让正在运行的实例切换一次静音 / 恢复 |
| `JustMute.exe --quit` | 让实例优雅退出（按设置恢复麦克风） |
| `JustMute.exe --autostart` | 静默启动，不自动打开设置窗口 |

`--toggle` 不会打断正在进行的快捷键录制，录制期间会被忽略。

内部参数（由程序的自动提权重启使用）：`--elevated-restart` 允许在旧实例的互斥量还存在时继续启动；`--adopt-mute` 表示接管旧实例的静音所有权，使重启后退出时能正确恢复。
