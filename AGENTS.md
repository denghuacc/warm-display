# WarmDisplay 工程指南

面向在本仓库工作的自动化代理。README 面向使用者；这里记录改代码前必须知道的约束。

## 目标

Windows 10/11 屏幕色温调节工具。React 界面 + Tauri 2 外壳 + Rust 后端，直接通过
`gdi32` 的 `SetDeviceGammaRamp` 为每台活动显示器写入 768 项 gamma ramp。不申请管理员
权限，不安装驱动或服务。

## 目录

| 路径 | 内容 |
| --- | --- |
| `src/` | React UI。`App.tsx` 是唯一页面，`lib/api.ts` 封装 Tauri 命令，`lib/temperature.ts` 是 UI 预览用的公式镜像 |
| `src-tauri/src/` | Rust 后端。`controller.rs` 持有状态并实现命令，`gamma.rs` 负责 ramp 数学与 Win32 调用 |
| `src-tauri/tauri.conf.json` | 窗口、NSIS 打包、CSP、WebView2 安装策略 |
| `scripts/tauri.mjs` | Tauri CLI 包装，保证 cargo 在 PATH 上 |
| `scripts/fix-windows-sdk.ps1` | 本机链接环境修复，可选，CI 不使用 |
| `build.cmd` | Windows 一键构建便携版与安装包 |
| `.github/workflows/` | `ci.yml` 检查，`release.yml` 打包与发布 |

## 常用命令

| 目的 | 命令 |
| --- | --- |
| 前端全量检查 | `bun run check`（typecheck + lint + test） |
| 单项 | `bun run typecheck`、`bun run lint`、`bun run test` |
| Rust 格式 | `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` |
| Rust 静态检查 | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` |
| Rust 单测 | `cargo test --manifest-path src-tauri/Cargo.toml` |
| 完整产物 | `cmd /c build.cmd`（便携版 + NSIS 安装包） |
| 硬件自检 | `dist\WarmDisplay.exe --selftest`（先退出正在运行的实例） |

Rust 编译依赖 `dist/` 存在，因为 `tauri::generate_context!` 会读取前端产物。新克隆仓库
先跑一次 `bun install && bun run build`，再执行 cargo 命令。

## 架构要点

- 前端只通过 `src/lib/api.ts` 调用命令。命令在 `src-tauri/src/lib.rs` 的
  `invoke_handler` 注册，实现位于 `controller.rs`，参数名在 JS 侧用 camelCase。
- `AppStateDto`（`controller.rs`）是前后端唯一的共享结构。改字段时同步
  `src/lib/api.ts` 与 `App.tsx`。
- `AppCore` 持有 `Settings`、显示器列表和失败信息。任何用户操作都经 `apply_all`
  写 ramp 并读回校验，最大误差不超过 `READBACK_TOLERANCE`（2）视为成功。
- 色温公式在 `gamma.rs::temperature_to_multipliers`；`src/lib/temperature.ts` 是界面
  即时预览的镜像实现。改公式必须两处同步，并更新 `gamma.rs` 的参考值测试。
- 显示器稳定键 = 接口 ID（`DeviceID`，回退 `DeviceString`，再回退 `\\.\DISPLAYn`）
  + 当前分辨率。断开的条目会被移除；新显示器继承全局色温。
- `WM_DISPLAYCHANGE` 由隐藏顶层窗口接收，700 ms 防抖后重新枚举并应用 ramp。
- 设置写入 `%APPDATA%\WarmDisplay\settings.json`（临时文件 + 重命名），日志写入
  同目录 `warmdisplay.log`。

## 硬约束

- 不申请管理员权限，不写 HKLM，不修改 Windows 夜间模式、驱动、服务或计划任务。
- 单台显示器失败不能中止其他显示器；错误写入状态栏和日志，不弹模态框。
- 新增 Tauri 命令需要同时改：`controller.rs`、`lib.rs` 的 handler 列表、
  `src/lib/api.ts`，并在 `App.tsx` 接入。
- 行为变更要有测试。Rust 单测放在对应文件底部 `#[cfg(test)]`；前端用 Vitest。
- 不提交 `dist/`、`src-tauri/target/`、`node_modules/` 或日志文件。
- 不引入新的运行时依赖，除非在 PR/提交说明里解释理由。

## 构建与运行陷阱

- Vite 构建会清空 `dist/`。`build.cmd` 必须在安装包构建完成后再复制便携 exe，
  否则刚复制的 exe 会被删除。
- 强制结束进程（任务管理器、崩溃）不会执行退出恢复，ramp 会保持着色；用
  `--selftest` 或应用内的“恢复默认”恢复线性。
- `--selftest` 会临时修改 ramp。运行前先退出正在运行的 WarmDisplay 实例。
- 便携版依赖 WebView2 运行时；NSIS 安装包会在缺失时下载引导程序。
- HDR、独占全屏、远程桌面或显示器休眠时，系统可能忽略 gamma ramp，这不是缺陷。

## 发布

版本号三处必须一致：`package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`。

```bat
git tag v0.1.0
git push origin v0.1.0
```

推送 `v*` 标签会触发 `.github/workflows/release.yml`：Windows runner 构建便携版
`WarmDisplay.exe` 和 NSIS 安装包，并附加到 GitHub Release。推送 `main` 只构建并上传
workflow artifact，不创建 Release。也可在 Actions 页面手动运行 Release 工作流。
