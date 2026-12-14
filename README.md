# 暖屏 WarmDisplay

Windows 10/11 屏幕色温调节小工具。界面用 React，外壳用 Tauri 2，后端用 Rust 直接调用 `gdi32` 的 `SetDeviceGammaRamp`，按显示器写入 768 项颜色查找表。支持多显示器、多显卡，不需要管理员权限。

> 技术栈：React 19 + Vite + TypeScript + Tauri 2 + Bun + Rust。原计划的 C# 单文件方案已被此实现替代。

## 快速开始

1. 运行 `build.cmd`，产物：
   - 便携版：`dist\WarmDisplay.exe`（双击即用）
   - 安装包：`src-tauri\target\release\bundle\nsis\*_x64-setup.exe`（当前用户安装，不需要管理员）
2. 双击便携版启动。窗口关闭按钮会隐藏到系统托盘，托盘右键菜单可显示主窗口、暂停/恢复、恢复默认、退出。

系统要求：Windows 10/11，已安装 WebView2 运行时。Windows 10 22H2 通常随 Edge 自带；本机已确认版本 159.0.4402.55。NSIS 安装包在缺少 WebView2 时会按需下载引导程序。

## 功能

- 色温滑块：2000 K – 8000 K，步进 100 K，默认 6000 K，实时显示数值和对应 RGB 比例。
- 预设：2700K 夜间、4000K 暖、5500K 柔和、6500K 原色、8000K 冷。
- 显示器列表：显示名称、分辨率、当前色温；每台可单独启用/停用，另有「应用到全部」。
- 暂停/恢复：暂停时所有显示器恢复线性 ramp，恢复后重新应用当前色温。
- 恢复默认：所有显示器写回线性 ramp（`i * 256`），滑块归 6500，状态显示「原色（线性）」。下一次拖动滑块或点预设会重新按公式应用。
- 开机启动：只写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的一个 `WarmDisplay` 字符串值；取消勾选即删除。带 `--autostart` 启动时窗口隐藏，只留托盘图标。
- 退出时恢复线性 ramp，除非勾选「退出时保留」。
- 设置保存在 `%APPDATA%\WarmDisplay\settings.json`，日志在 `%APPDATA%\WarmDisplay\warmdisplay.log`。
- 失败信息显示在窗口底部状态栏，不弹模态框；某台显示器失败不会中止其他显示器。
- 深色/浅色主题跟随系统（CSS `prefers-color-scheme`，WebView2 跟随 Windows 应用主题）。

## 原理

### 颜色查找表

每台显示器的 ramp 是 768 个 16 位值：256 项红色、256 项绿色、256 项蓝色。

- 原色（线性）ramp：`ramp[i] = i * 256`，最大值 65280。不是 `i * 257`。
- 色温转 RGB 使用 Tanner Helland 近似：`t = Kelvin / 100`；`t <= 66` 时 `R = 255`，`G = 99.4708025861*ln(t) - 161.1195681661`，`B = 138.5177312231*ln(t-10) - 305.0447927307`（`t <= 19` 时 `B = 0`）；`t > 66` 时 `R = 329.698727446*(t-60)^-0.1332047592`，`G = 288.1221695283*(t-60)^-0.0755148492`，`B = 255`。
- 三通道先除以 255，再按最大通道归一化，保证最亮通道为 1.0。
- 最终 `ramp[i] = clamp(round(i * 256 * channelMultiplier), 0, 65535)`。

### 多显示器与多显卡

- 通过 `EnumDisplayMonitors` + `GetMonitorInfoW` 枚举活动显示器，再对每个 `\\.\DISPLAYn` 调用 `CreateDCW("DISPLAY", "\\.\DISPLAYn", NULL, NULL)` 取得独立 DC，分别写入 ramp。仅写主屏在 Intel + NVIDIA 双显卡环境下不够。
- 非活动显示器（例如本机的 GameViewer 虚拟屏 DISPLAY8-10）不会出现在 `EnumDisplayMonitors` 结果中，自动跳过；`--selftest` 会把跳过的设备打印出来。
- 稳定键 = 显示器接口 ID（`DeviceID`，回退 `DeviceString`，再回退 `\\.\DISPLAYn`）+ 当前分辨率。DISPLAY 编号变化不会错配；分辨率变化会生成新键，新条目继承全局色温。
- 写入后立即用 `GetDeviceGammaRamp` 读回，逐项比较 768 个值；误差不超过 2 视为成功。失败会记录显示器名、阶段和 Win32 错误码，并继续处理其他显示器。

### 显示设置变化

后台线程创建一个隐藏的顶层窗口接收 `WM_DISPLAYCHANGE`（消息专用窗口收不到广播），700 ms 防抖后重新枚举显示器、移除已断开条目、给新显示器继承全局色温，并重新应用 ramp，同时通知界面刷新。这覆盖分辨率变化、拔插显示器、扩展/复制模式切换。

## 命令行

在 `cmd` 中运行（输出同时写入 `%APPDATA%\WarmDisplay\`）。`--selftest` 会临时修改 ramp，请先退出正在运行的 WarmDisplay：

```bat
dist\WarmDisplay.exe --selftest
dist\WarmDisplay.exe --selftest --keep
dist\WarmDisplay.exe --selftest --full
dist\WarmDisplay.exe --dump
dist\WarmDisplay.exe --dump --full
```

- `--selftest`：逐台显示器打印名称、设备名、稳定键、分辨率、色温 RGB 比例、设置前 ramp、6000K 设置后读回 ramp、逐通道最大误差、PASS/FAIL；再写入线性 ramp 并校验是否精确等于 `i * 256`。默认结束后恢复线性；`--keep` 保留 6000K 着色。
- `--dump`：只读打印当前 ramp，不修改任何显示器。用于验证退出后是否恢复线性。
- `--full`：打印全部 256 个通道值；默认按 16 步采样以缩短输出。
- 输出文件：`%APPDATA%\WarmDisplay\selftest.txt` / `dump.txt`。
- 退出码：0 全部通过，1 有失败。

## 构建与测试

前置：Bun ≥ 1.4、Rust MSVC 工具链（`rustup`）、Visual Studio C++ 生成工具（含 Windows SDK）、WebView2 运行时。

> `src-tauri/.cargo/config.toml` 把 crates.io 指向中科大镜像以加快依赖下载；不需要时可删除该文件或换回官方源。

```bat
build.cmd
```

只构建前端：`bun run build`。开发模式：`bun run tauri dev`。

检查（与 CI 相同）：

```bat
bun run check
cd src-tauri
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

> Rust 编译需要 `dist/` 已存在。新克隆仓库先执行 `bun install && bun run build`。
> 工程约定与架构说明见 `AGENTS.md`。

## 发布

推送 `v*` 标签会触发 GitHub Actions，在 Windows runner 上构建便携版和 NSIS 安装包，并附加到对应的 GitHub Release：

```bat
git tag v0.1.0
git push origin v0.1.0
```

版本号需同时修改 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`；工作流会校验标签与 `tauri.conf.json` 的版本一致。推送 `main` 只运行检查和 artifact 构建，不创建 Release；也可以在 Actions 页面手动运行 Release 工作流。

## 设置文件

`%APPDATA%\WarmDisplay\settings.json` 示例：

```json
{
  "version": 1,
  "globalTemperature": 6000,
  "paused": false,
  "linearOverride": false,
  "preserveOnExit": false,
  "autostart": false,
  "displays": {
    "\\\\?\\DISPLAY#AOC24B3#5&...|1920x1080": {
      "temperature": 6000,
      "enabled": true
    }
  }
}
```

写入采用临时文件 + 重命名；JSON 损坏时会改名为 `settings.json.bak` 并使用默认值。

## 明确不做

- 不修改 Windows 夜间模式的注册表或 CloudStore。
- 不写 HKLM，不安装/修改驱动、服务、计划任务或系统组件。
- 不申请管理员权限；清单保持 `asInvoker`。
- 不引入第三方 NuGet 包（技术栈已改为 Tauri/Rust）。

## 已知限制

- Tauri 依赖 WebView2 运行时；这是相对纯 C# 单 exe 方案的主要代价。本机已安装，便携版可直接运行。
- HDR、独占全屏游戏、远程桌面、显示器休眠时，系统或驱动可能忽略 gamma ramp。这是系统行为；本工具不重试轰炸，只在下次显示设置变化或用户操作时重试。
- 驱动可能对 16 位 ramp 做量化，读回误差可能大于 2；`--selftest` 会打印实际误差。
- 强制结束进程（任务管理器结束任务、崩溃）不会执行退出恢复；只有正常退出会。若勾选「退出时保留」，ramp 会一直保留到下次启动或系统重置。
- Linux/macOS 未适配；当前实现只针对 Windows。
