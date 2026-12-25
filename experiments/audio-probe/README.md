# JustMute Core Audio 采集端点探针（`experiments/audio-probe`）

独立 Rust 工程，使用本机 Cargo 缓存中的 **`windows = "=0.62.2"`**（`windows-core = "=0.62.2"`），
验证 JustMute 需要的全部 Core Audio 只读路径：活动采集端点枚举、默认通信/默认输入设备、
端点 ID、友好名称、`IAudioEndpointVolume::GetMute` 静音状态，并编译校验 `SetMute` 签名与
`IAudioEndpointVolumeCallback` 实现模式。

> **只读保证**：本探针只调用 `EnumAudioEndpoints`、`GetCount`、`Item`、`GetId`、
> `OpenPropertyStore`、`GetValue`、`GetDefaultAudioEndpoint`、`Activate`、`GetMute`。
> **从未调用 `SetMute`**，未注册任何音频回调，未播放声音，未修改注册表或系统设置。
> 连续运行两次输出完全一致（静音状态两次均为 `UNMUTED / BOOL(0)`）。

## 实测环境与命令

| 项目 | 值 |
|---|---|
| `rustc --version` | `rustc 1.100.1 (20ddd017e 2026-11-25)` |
| `cargo --version` | `cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| 依赖 | `windows 0.62.2`、`windows-core 0.62.2`（全部来自本地缓存，`--offline` 可构建） |
| 链接器 | MSVC `link.exe` 由 Cargo 自动发现；**无需** `vcvars`、`cmd /c` 或手改 `PATH` |

在 `C:\Users\Administrator\workspace\justmute\experiments\audio-probe` 下直接执行：

```powershell
cargo build --offline
cargo run --offline
cargo test --offline
cargo clippy --offline --all-targets
```

全部退出码 0；本工程自身零警告（clippy 也干净）。

> 备注：构建日志里可能出现一条
> `warning: unused build dependency 'winresource' --> C:\Users\Administrator\workspace\justmute\Cargo.toml:38`
> 以及 `justmute (manifest) generated 1 warning`。那是 Cargo 解析父目录清单时的输出，来自根
> `justmute` 清单，不是本工程；本工程的 `Cargo.lock` 与 `target/` 都位于 `experiments/audio-probe/` 内，
> 未写入根目录。

## 实际运行输出（`output.txt`）

```
=== JustMute Core Audio probe (read-only) ===
windows crate: 0.62.2 (pinned in Cargo.toml)
SetMute is NEVER called by this probe.

[1] Active capture endpoints: EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
    count = 1
  #0
      id            : {0.0.1.00000000}.{cc2005ed-e773-4399-a78d-acbfad9092df}
      friendly name : Mic (MCHOSE V9 Turbo+)
      mute state    : UNMUTED  (GetMute -> BOOL(0))
      roles         : default eCommunications, default eConsole

[2] Default capture endpoints: GetDefaultAudioEndpoint(eCapture, role)
  role = eCommunications:
      id            : {0.0.1.00000000}.{cc2005ed-e773-4399-a78d-acbfad9092df}
      friendly name : Mic (MCHOSE V9 Turbo+)
      mute state    : UNMUTED  (GetMute -> BOOL(0))
  role = eConsole:
      id            : {0.0.1.00000000}.{cc2005ed-e773-4399-a78d-acbfad9092df}
      friendly name : Mic (MCHOSE V9 Turbo+)
      mute state    : UNMUTED  (GetMute -> BOOL(0))

[3] Summary
    JustMute target = default communications capture endpoint
      friendly name : Mic (MCHOSE V9 Turbo+)
      id            : {0.0.1.00000000}.{cc2005ed-e773-4399-a78d-acbfad9092df}
      mute state    : UNMUTED  (GetMute -> BOOL(0))
      present in active capture list: yes
    eCommunications == eConsole default endpoint: yes
    SetMute called by this probe: NO (read-only; no audio state was changed)
```

结论：当前机器活动采集端点只有 **`Mic (MCHOSE V9 Turbo+)`**；
`GetDefaultAudioEndpoint(eCapture, eCommunications)` 与 `eConsole` 返回同一个端点，
ID 为 `{0.0.1.00000000}.{cc2005ed-e773-4399-a78d-acbfad9092df}`，当前 `GetMute -> BOOL(0)`（未静音）。
JustMute 应以 **`eCapture + eCommunications`** 作为热键目标（与 Windows “默认通信设备”一致）。

`cargo test --offline`：2 个测试通过，验证可选回调对象可构造，并端到端验证
`OnNotify -> PostMessageW -> 隐藏 message-only 窗口` 能收到 `WM_JUSTMUTE_VOLUME_CHANGED`（`wParam = 1`）。
测试**未注册**任何 Core Audio 回调。

## Cargo.toml：精确 features 与原因

```toml
[dependencies]
windows-core = "=0.62.2"          # `#[implement]` 宏展开需要（见下文“回调的坑”）
windows = { version = "=0.62.2", features = [
    "Win32_Foundation",                      # BOOL, HWND, RPC_E_CHANGED_MODE, E_FAIL
    "Win32_Devices_FunctionDiscovery",       # PKEY_Device_FriendlyName
    "Win32_Media_Audio",                     # IMMDeviceEnumerator/IMMDevice/IMMDeviceCollection,
                                             # eCapture/eConsole/eCommunications, MMDeviceEnumerator,
                                             # DEVICE_STATE_ACTIVE, AUDIO_VOLUME_NOTIFICATION_DATA
    "Win32_Media_Audio_Endpoints",           # IAudioEndpointVolume, IAudioEndpointVolumeCallback
    "Win32_System_Com",                      # CoInitializeEx/CoCreateInstance/CoTaskMemFree/STGM_READ
    "Win32_System_Com_StructuredStorage",    # PROPVARIANT (+ Drop/Display/BSTR 转换), IMMDevice::Activate
    "Win32_System_Variant",                  # PROPVARIANT 存在的前提（#[cfg] 依赖它）
    "Win32_UI_Shell_PropertiesSystem",       # IPropertyStore
    "Win32_UI_WindowsAndMessaging",          # PostMessageW, WM_APP（回调示例）
] }
```

要点：

- **`Win32_System_Variant` 必须显式开启**：`windows` 0.62 的 `PROPVARIANT` 本身带有
  `#[cfg(feature = "Win32_System_Variant")]`；缺了它 `GetValue`、`Activate` 会报类型不存在。
- `Win32_Media_Audio_Endpoints` 自动依赖 `Win32_Media_Audio`；两个都写上是为了明确表达用途。
- 只做枚举 + 名称 + `GetMute`（不编译 `volume_callback.rs`）时，可去掉
  `Win32_UI_WindowsAndMessaging`；`Win32_Foundation` 虽被传递启用，直接使用 `BOOL`/`HWND` 时建议显式列出。
- 根 `justmute` 工程若使用回调宏，需要补上直接依赖 `windows-core = "=0.62.2"`（见下）。

## 关键结论与 `windows` 0.62.2 的坑

1. **模块位置变了**：`IAudioEndpointVolume`、`IAudioEndpointVolumeEx`、
   `IAudioEndpointVolumeCallback` 在
   `windows::Win32::Media::Audio::Endpoints`（feature `Win32_Media_Audio_Endpoints`），
   不在 `windows::Win32::Media::Audio`。`AUDIO_VOLUME_NOTIFICATION_DATA` 仍在
   `windows::Win32::Media::Audio`。
2. **`PKEY_Device_FriendlyName` 不在 `UI::Shell::PropertiesSystem`**，而在
   `windows::Win32::Devices::FunctionDiscovery`（feature `Win32_Devices_FunctionDiscovery`）。
   值是 `PROPERTYKEY { fmtid: a45c254e-df1c-4efd-8020-67d146a850e0, pid: 14 }`。
3. **CLSID 常量名没有 `CLSID_` 前缀**：是
   `windows::Win32::Media::Audio::MMDeviceEnumerator`
   （`bcde0395-e52f-467c-8e3d-c4579291692e`）。
   `CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?` 得到 `IMMDeviceEnumerator`。
4. **COM 初始化**：先 `CoInitializeEx(None, COINIT_MULTITHREADED)`（返回 `HRESULT`，
   `S_OK`/`S_FALSE` 都算成功；若是 `RPC_E_CHANGED_MODE` 说明线程已是别的套间，可继续用但不要
   `CoUninitialize`）。`ComGuard` 必须比 `AudioProbe` 先声明，保证接口先释放再反初始化。
5. **`GetId` 的字符串要手动释放**：返回 `PWSTR`，由 `CoTaskMemAlloc` 分配；用
   `raw.to_string()` 复制后必须 `CoTaskMemFree(Some(raw.0 as *const c_void))`。

## 关键签名（`windows` 0.62.2 源码实测）

```rust
// windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume
pub unsafe fn GetMute(&self) -> windows::core::Result<windows::core::BOOL>;
pub unsafe fn SetMute(&self, bmute: bool, pguideventcontext: *const windows::core::GUID)
    -> windows::core::Result<()>;
pub unsafe fn RegisterControlChangeNotify<P0>(&self, pnotify: P0) -> windows::core::Result<()>
where P0: windows::core::Param<IAudioEndpointVolumeCallback>;
pub unsafe fn UnregisterControlChangeNotify<P0>(&self, pnotify: P0) -> windows::core::Result<()>
where P0: windows::core::Param<IAudioEndpointVolumeCallback>;

// windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolumeCallback
pub unsafe fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA)
    -> windows::core::Result<()>;

// 实现用 trait（windows::Win32::Media::Audio::Endpoints）
pub trait IAudioEndpointVolumeCallback_Impl: windows_core::IUnknownImpl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()>;
}

// windows::Win32::Media::Audio
pub unsafe fn EnumAudioEndpoints(&self, dataflow: EDataFlow, dwstatemask: DEVICE_STATE)
    -> Result<IMMDeviceCollection>;              // eCapture, DEVICE_STATE_ACTIVE
pub unsafe fn GetDefaultAudioEndpoint(&self, dataflow: EDataFlow, role: ERole)
    -> Result<IMMDevice>;                        // eCapture, eCommunications / eConsole
// IMMDevice
pub unsafe fn OpenPropertyStore(&self, stgmaccess: STGM) -> Result<IPropertyStore>;
pub unsafe fn Activate<T>(&self, dwclsctx: CLSCTX, pactivationparams: Option<*const PROPVARIANT>)
    -> Result<T> where T: windows::core::Interface;
// IPropertyStore
pub unsafe fn GetValue(&self, key: *const PROPERTYKEY) -> Result<PROPVARIANT>;
```

### `GetMute` 是 `BOOL`，`SetMute` 是 `bool` + `*const GUID`

- **`GetMute` 返回 `Result<windows::core::BOOL>`**，`BOOL` 是 `windows-result` 里的透明
  `i32` 包装（`pub struct BOOL(pub i32)`），**不是 Rust `bool`**。
  `BOOL(0)` = 未静音；非 0（Windows 通常写 `-1` / `0xFFFF_FFFF`，即 `TRUE`）= 静音。
  用 `.as_bool()` 转 `bool`；`EndpointInfo` 同时保存逻辑值 `muted` 与原始 `mute_raw: i32`。
  Vtbl 层签名：`unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT`。
- **`SetMute` 的签名不同**：`bmute: bool`（windows crate 内部 `.into()` 转成 `BOOL`），
  `pguideventcontext: *const windows::core::GUID`，**是裸指针，不是 `Option<*const GUID>`**。
  不需要事件上下文时传 `std::ptr::null()`；要标识调用方可传 `&event_guid`，
  该 GUID 会出现在回调的 `guidEventContext` 中（`GUID::zeroed()` 亦可，但 `null` 是文档推荐的
  “无事件上下文”写法）。返回 `Result<()>`（`S_OK` 映射为 `Ok(())`）。
- 源码中只有 `src/audio_probe.rs` 的 `set_mute()` 一处出现 `SetMute` 调用
  （`pub fn set_mute(volume, muted) { unsafe { volume.SetMute(muted, ptr::null()) } }`），
  以及它的便捷包装 `set_endpoint_mute(device, muted)`；**两者仅用于编译校验，二进制和测试都不调用**。
  `main.rs` 中没有它们，`RegisterControlChangeNotify` 也没有任何真实调用点。

### 枚举 / 默认端点 / 静音（`src/audio_probe.rs`）

```rust
let enumerator: IMMDeviceEnumerator =
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
let collection: IMMDeviceCollection =
    unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)? };
let count = unsafe { collection.GetCount()? };
for i in 0..count {
    let device: IMMDevice = unsafe { collection.Item(i)? };
    // ...
}

// 默认通信麦克风 / 默认输入设备
let comms: IMMDevice = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications)? };
let console: IMMDevice = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)? };

// 激活端点音量接口并只读 GetMute
let volume: IAudioEndpointVolume =
    unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)? };
let raw: windows::core::BOOL = unsafe { volume.GetMute()? };  // 实测 BOOL(0)
let muted: bool = raw.as_bool();
```

`device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)` 的 `None` 是
`pactivationparams = NULL`；`Activate` 在 0.62 里要求
`Win32_System_Com_StructuredStorage` + `Win32_System_Variant` 同时开启。

### 友好名称：`OpenPropertyStore` → `PKEY_Device_FriendlyName` → `PROPVARIANT` → `String`

```rust
pub fn friendly_name(device: &IMMDevice) -> Result<String> {
    unsafe {
        let store: IPropertyStore = device.OpenPropertyStore(STGM_READ)?;
        let value = store.GetValue(&PKEY_Device_FriendlyName)?;   // PROPVARIANT
        // 内部调用 PropVariantToBSTR，同时兼容 VT_LPWSTR（设备友好名常见）与 VT_BSTR
        let bstr: BSTR = BSTR::try_from(&value)?;
        Ok(bstr.to_string())
    }
}
```

- `STGM_READ` = `STGM(0)`，只读；`OpenPropertyStore` 需要
  `Win32_System_Com` + `Win32_UI_Shell_PropertiesSystem`。
- `PROPVARIANT`（`Windows::Win32::System::Com::StructuredStorage`）在开启
  `Win32_System_Variant` + `Win32_System_Com_StructuredStorage` 时由 windows crate 扩展提供：
  `Drop`（自动 `PropVariantClear`）、`Display`、`Clone`、`TryFrom<&PROPVARIANT> for BSTR` 等。
  因此它无需手动 `PropVariantClear`。
- 也可用 `value.to_string()`（`Display` 走 `BSTR::try_from(self).unwrap_or_default()`），
  但失败时会静默得到空串，所以可复用代码里用 `BSTR::try_from(&value)?` 保留错误。
- 该路径在当前机器实测得到 `Mic (MCHOSE V9 Turbo+)`。

### 可选示例：`IAudioEndpointVolumeCallback` 转发到 `HWND`

`src/volume_callback.rs` 可编译并已通过单元测试，但**从未注册到 Core Audio**。
`windows` 0.62 的正确写法（与旧版教程里 `impl IFoo_Impl for MyStruct` 不同）：

```rust
use windows::core::{implement, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::AUDIO_VOLUME_NOTIFICATION_DATA;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_JUSTMUTE_VOLUME_CHANGED: u32 = WM_APP + 0x4A4D;

#[implement(IAudioEndpointVolumeCallback)]
pub struct VolumeCallback { hwnd: AtomicIsize }

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    #[allow(clippy::not_unsafe_ptr_arg_deref)]  // trait 方法是 safe，但 COM 保证指针当次有效
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if pnotify.is_null() { return Ok(()); }
        let muted = unsafe { (*pnotify).bMuted.as_bool() };
        let hwnd = HWND(self.hwnd.load(Ordering::Relaxed) as *mut c_void);
        if !hwnd.0.is_null() {
            let _ = unsafe {
                PostMessageW(Some(hwnd), WM_JUSTMUTE_VOLUME_CHANGED,
                             WPARAM(muted as usize), LPARAM(0))
            };
        }
        Ok(())
    }
}
```

踩坑记录（均已验证）：

- **必须直接依赖 `windows-core = "=0.62.2"`**。只依赖 `windows` 时，`#[windows::core::implement]`
  展开成 `::windows_core::...` 绝对路径，会报
  `cannot find windows_core in the list of imported crates`。`windows::core` 只是
  `pub use windows_core`，不等于 extern prelude 里有 `windows_core`。
- 属性里写的接口类型（`IAudioEndpointVolumeCallback`）必须在**作用域内**，否则报
  `cannot find type IAudioEndpointVolumeCallback in this scope`。
- 0.62 里 trait 实现要写给**宏生成的 `VolumeCallback_Impl`**，不是 `VolumeCallback`；
  生成类型 `Deref<Target = VolumeCallback>`，所以方法内可 `self.hwnd...`，类型转换用
  `let cb: IAudioEndpointVolumeCallback = VolumeCallback::new(hwnd).into();`。
- 回调线程里只做拷贝与 `PostMessageW`（非阻塞）；`AUDIO_VOLUME_NOTIFICATION_DATA` 指针仅在
  `OnNotify` 调用期间有效，不要保存。`wParam` 传静音位，`lParam = 0`，UI 线程收到消息后
  重新 `GetMute` 为准（系统可能合并通知）。
- `HWND` 在 windows 里不是 `Send/Sync`；示例把它存成 `AtomicIsize`，生成的 agile COM 对象
  （`#[implement]` 默认自动实现 `IAgileObject`/`IMarshal`）因此仍满足 `Send + Sync`。
- trait 的 `OnNotify` 是 safe fn 却接收裸指针，`clippy::not_unsafe_ptr_arg_deref` 默认 deny；
  在方法上加 `#[allow(clippy::not_unsafe_ptr_arg_deref)]` 并注释 COM 有效性约定即可。

真实应用里的注册方式（**探针没有执行**）：

```rust
let callback: IAudioEndpointVolumeCallback = VolumeCallback::new(hwnd).into();
unsafe { volume.RegisterControlChangeNotify(&callback)? };
// 保持 callback 存活；退出时用同一对象注销：
// unsafe { volume.UnregisterControlChangeNotify(&callback)? };
```

## 声量可视化探针（2026-12 新增）

主探针（`audio-probe`）仍是只读静音状态探针；下面两个独立 bin 用于验证声量可视化依赖的
采集端点峰值表行为，它们不调用 `SetMute`，也不读取/保存音频样本内容：

```powershell
cargo run --bin level_probe -- 3.0          # 每 100 ms 打印 IAudioMeterInformation::GetPeakValue
cargo run --bin stream_meter_probe -- 4.0   # 自己开一条共享采集流，再观察端点峰值
```

- `level_probe`：仅在没有任何采集流时，本机默认通信麦克风的端点峰值长期为 `0.00000`；
  一旦有程序（例如播放器/录音）在采集，就会出现约 0.001–0.04 的底噪/语音峰值。
- `stream_meter_probe`：用 `IAudioClient::Initialize(AUDCLNT_SHAREMODE_SHARED, ..., 200 ms)`
  打开一条不调用 `GetBuffer` 的采集流后，端点峰值开始出现非零值（约 0.001 级别的底噪）；
  `Stop()` 后读数归零。主程序正是据此在可视化启用且麦克风开启时按需开流。

> 静态 `audio-probe` 的“只读保证”针对默认二进制（`src/main.rs`）；两个新 bin 不参与
> `cargo test`，也不由默认运行触发。`stream_meter_probe` 会短暂占用共享采集流（4 秒），
> 运行前请确认可以接受 Windows 显示麦克风使用中指示。

## 可复用 API（`justmute_audio_probe`）

| 文件 | 内容 |
|---|---|
| `src/audio_probe.rs` | `ComGuard`、`AudioProbe`、`EndpointInfo`、`device_id`、`open_property_store`、`friendly_name`、`endpoint_volume`、`get_mute`、`endpoint_muted`、`probe_endpoint`、`set_mute` / `set_endpoint_mute`（仅编译校验，勿在探针调用） |
| `src/volume_callback.rs` | `VolumeCallback` + `WM_JUSTMUTE_VOLUME_CHANGED` + 2 个单元测试；未注册 |
| `src/main.rs` | 只读命令行探针，打印 `[1]` 枚举 / `[2]` 默认端点 / `[3]` 摘要 |
| `src/lib.rs` | 导出 `audio_probe`、`volume_callback` |
| `output.txt` | 上述实际运行输出 |
| `Cargo.toml` / `Cargo.lock` | 精确依赖与 features |

集成到主程序（截至本探针完成时，根 `Cargo.toml` 已开启上表全部 features 且版本同为 0.62.2）：

- 把 `audio_probe.rs` 内的函数/`AudioProbe` 直接复制或作为模块引入；调用前先建 `ComGuard`，
  并把 guard 声明在 `AudioProbe` 之前。
- 应用热键切换：`endpoint_muted(&device)?` 读当前状态 → `set_endpoint_mute(&device, !current)?`。
  本次探针**没有**执行这一步。
- 用回调做外部静音变更同步时：另加 `windows-core = "=0.62.2"` 直接依赖，复制
  `volume_callback.rs`，在 UI 线程处理 `WM_JUSTMUTE_VOLUME_CHANGED` 时重读 `GetMute`。

可复用代码关键行：`src/audio_probe.rs:115-155`（枚举/默认端点）、
`src/audio_probe.rs:160-212`（ID 与友好名称）、
`src/audio_probe.rs:214-262`（`IAudioEndpointVolume` 获取、`GetMute`/`SetMute`）、
`src/volume_callback.rs:45-91`（回调实现）。
