# Handoff: 11-27-window-unfocus-white

接手的 agent 从这里开始读。根因已经验证，方向和范围也已经和用户确认过（2026-11-27）。不要再重新调查，也不要改方向；如果做不了，先停下来问用户。

## 一句话

Windows 暗色玻璃现在用的是未公开的 `SetWindowCompositionAttribute` accent 4，背景色会随窗口后面的窗口变化，所以切换应用时会变黑或变灰。在 Win11 22621 及以上改用 `DWMWA_SYSTEMBACKDROP_TYPE = 3`（系统 Acrylic），旧系统保留 accent 4。只改材质，不改任何默认外观值。

## 阅读顺序

1. `prd.md`：现象、取色证据、根因验证、材质试用结果、需求 R1–R6 和验收标准。
2. `evidence/`：
   - `user-report.png`：用户报告时的截图。
   - `accent4-split.png`：复现的现状，后面左白右黑时，窗口左半灰、右半黑。
   - `acrylic-system-split.png`：目标效果，窗口颜色一致。
   - `mica-split.png`：对照组。
3. `tools/`：
   - `backdrop.ps1`：从外部切换任意窗口的材质，用来对照实现前后的效果。
   - `backdrop-test.ps1`：在窗口后面放白、黑、左白右黑背景板，截屏取色，用来验收。用法见 `prd.md`。

## 代码位置（origin/main 7106f9c1）

- `vendor/gpui-pre-windows/src/window.rs:915-940`：`set_background_appearance`。现在的 Blurred 分支是 `set_window_composition_attribute(hwnd, Some((0,0,0,0)), 4)`。
- `vendor/gpui-pre-windows/src/window.rs:1604-1626`：`dwm_set_window_composition_attribute`，已经带有 22621 的版本判断。现有的 Mica 分支既不关掉 accent，也不扩展边框到客户区。补齐这两步时，要同时处理好 Mica 分支。
- `vendor/gpui-pre-windows/src/util.rs:133-148`：暗色模式属性 `configure_dwm_dark_mode`。
- `vendor/gpui-pre-windows/src/directx_renderer.rs:386-392`：除 Opaque 外都清成透明，这一点不用改。
- `crates/monocode-gpui/src/theme.rs:205-216`：`window_glass` 和 `window_backdrop`。
- 用到玻璃背景的窗口：`main.rs:608`、`shell/quick_composer.rs:123`、`monos/floating.rs:629`，以及 `shell.rs:9766-9770`（主题变化时重新设置）。

## 注意

- 这是 Windows 专属的改动，要用 `cfg(target_os = "windows")` 隔离。macOS 和 Linux 不能有任何变化。CI 会在 Linux 和 Windows 上跑 GPUI。
- 按 CLAUDE.md「Developing the native app」：从 origin/main 新建工作树，先复制构建缓存，只用 native-dev 别名，整个任务只跑一轮测试。
- 本任务目录只存在于主检出的工作区里（未跟踪）。新建工作树后把它复制过去，和代码一起提交。
- 验收必须在真实的 Windows 11 上用 `tools/backdrop-test.ps1` 跑一遍，并让用户亲自切换应用确认。这个视觉 bug 修没修好，以用户确认为准。
- 用户当前运行的 Monoptah 窗口是从外部临时切到系统 Acrylic 的，重启后会恢复原样。不要把它当成实现已经生效的证据。
