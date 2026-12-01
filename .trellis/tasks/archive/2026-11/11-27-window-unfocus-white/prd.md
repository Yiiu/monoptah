# Windows 暗色玻璃改用系统 Acrylic（修切换应用时背景变色）

## Goal

在 Windows 上，切到别的应用再切回来时，Native 窗口经常丢掉正常的背景色：要么只剩一层黑色的磨砂效果，要么整窗变成纯白。过一会儿会自己恢复。macOS 上没有这个问题。找到根因并修掉。

## 现象（用户报告，2026-11-27）

- 触发：切换应用（失焦，或者再切回来）。发生的概率高，但不是每次都出现。
- 表现 A：背景色没了，只剩黑色的磨砂效果。
- 表现 B：整个页面变成纯白，文字还在。
- 一段时间后自动恢复。
- 只在 Windows 上出现。

## 环境与已查到的事实（只读核对，origin/main 7106f9c1）

- 用户的外观设置（`monocode.db.gpui.sqlite3` 的 settings）：`theme: dark`，`theme_dark_lightness: 0`，`sidebar_opacity: 80`，`sidebar_blur: 24`，`body_glass: true`，`inset_glass: true`。因此走的是暗色玻璃：
  - `shell` 是亮度为 0 的黑色，alpha 0.8；`pane` alpha 0.28；`inset_pane` alpha 0（`theme.rs:97-118`）。
  - 窗口背景是 `WindowBackgroundAppearance::Blurred`（`theme.rs:211`）。在 Windows 上，它对应 `SetWindowCompositionAttribute` 的 accent state 4（acrylic），渐变色为 (0,0,0,0)（`vendor/gpui-pre-windows/src/window.rs:929-931`）。
- 渲染器每帧都先清屏：Opaque 清成白色 `[1,1,1,1]`，其他背景一律清成全透明 `[0,0,0,0]`，然后再画场景（`vendor/gpui-pre-windows/src/directx_renderer.rs:386-392`）。所以只要某一帧没有画出根节点的 `shell_fill`，就只剩系统的 acrylic，看起来就是表现 A。
- 显卡设备丢失后进入恢复流程时，会跳过这些帧（`skip_draws`，`directx_renderer.rs:363-378`）。但 `~/Library/Logs/Monoptah Native/gpui.log`（Windows 上也写在这里）里没有任何设备丢失的记录，只有每次启动时的 DXGI 调试接口警告。不过设备丢失的日志级别可能低于这个文件记录的级别，所以这条线还不能排除。
- 应用只在 `window_glass` 的结果变化时，才重新调用 `set_background_appearance`（`shell.rs:9766-9770`）。窗口激活回调（`shell.rs:9834-9849`）不改任何颜色或背景。

## 截图证据（2026-11-27，表现 A）

- 截图里窗口左侧大部分区域是 `#2c2c2c`。往右在 x≈1400–1900（原图 2137 宽）之间，颜色平滑地过渡到 `#060606`。过渡带上下贯通、边缘柔和，是一条竖直的模糊边。界面元素本身（文字、图标、标签页、预览图）都正常绘制，没有缺失。
- 这和"某一帧没画出根背景"对不上：那种情况会是整窗同时变色，不会出现一条柔和的竖直过渡带。更符合的解释是：**窗口背景透出的是系统 acrylic 模糊后的"窗口后面的东西"**。按用户设置，`shell` 是亮度 0 的黑色、alpha 0.8，于是看到的颜色约等于 0.2 × 窗口后面内容的模糊亮度：
  - 后面是浅色窗口（亮度约 220）时：0.2 × 220 ≈ 44，即 `#2c2c2c`。这正是用户眼中"正常"的灰色。
  - 后面是深色桌面时：接近 `#060606`，即"只剩黑色磨砂"。
  - 过渡带就是后面那个窗口的边缘被模糊后的样子。
- 切换应用会改变窗口后面的层叠顺序，所以背景色跟着变。"过一会儿又好了"，可能是 DWM 对失焦窗口的 acrylic 背景更新有延迟，也可能是后面的窗口又回来了。这一点还没有验证。
- 结论（待用户确认）：表现 A 很可能不是渲染 bug，而是 acrylic 玻璃按设计透出了背景。只是在亮度 0 加 80% 不透明的设置下，"正常的灰"本身就取决于窗口后面是什么，所以一切应用就变。表现 B（纯白）用这个解释不了，因为 80% 黑色叠在任何东西上都不可能是纯白。如果再出现，需要单独截图。

## 验证结果（2026-11-27，已确认表现 A 的根因）

做法：在运行中的 Monoptah Native 窗口正后方放一块无边框的 WinForms 背景板，大小和窗口一致，不抢焦点。背景板依次换成纯白、纯黑、左白右黑，每次用 `CopyFromScreen` 截一张屏。脚本和截图在 `%LOCALAPPDATA%\Temp\bgtest\`。

| 窗口后面 | 侧边栏 | 主区域 | 停靠区 |
|---|---|---|---|
| 纯白 | `#2d2d2d` | `#2c2c2c` | `#2c2c2c` |
| 纯黑 | `#0d0d0d` | `#020202` | `#010101` |
| 左白右黑 | 左半边 `#2c2c2c`，右半边 `#010101`，中间是一条柔和的竖直过渡带 | | |

- 后面是纯白时，就是用户眼中"正常"的灰（`#2c2c2c`）。后面是纯黑时，就是"只剩黑色磨砂"（`#01`–`#0d`，和 bug 截图里的 `#060606` 一致）。左白右黑完整复现了 bug 截图的样子。
- **根因**：Windows 上的暗色玻璃使用 acrylic 背景（accent state 4，tint 为 0），窗口底色画的是亮度 0 的黑色、alpha 0.8（`theme_dark_lightness: 0`，`sidebar_opacity: 80`）。最终看到的背景色，完全取决于 acrylic 模糊之后、窗口后面那些窗口的亮度。切换应用会改变后面的层叠顺序，背景色就跟着变。这不是渲染或绘制的 bug。
- macOS 的 vibrancy 材质自带一层 tint，所以对后面的内容没这么敏感，这和"只在 Windows 上出现"对得上。
- 表现 B（整窗纯白）用这个解释不了，这次也没有复现。如果再出现，需要单独截图。

## 材质试用（2026-11-27）

用 `%LOCALAPPDATA%\Temp\bgtest\backdrop.ps1` 从外部切换正在运行的窗口：先关掉 accent，再把边框扩展到客户区（`DwmExtendFrameIntoClientArea` 设 -1），打开暗色模式，最后设置 `DWMWA_SYSTEMBACKDROP_TYPE`。每种材质都用白、黑、左白右黑三块背景板测试。

| 材质 | 后面纯白 / 纯黑 / 左白右黑 | 主区域颜色 |
|---|---|---|
| 当前（未公开 accent 4） | 随后面的窗口变化 | `#2c2c2c` / `#020202` / 左右两半各不相同 |
| Mica（类型 2） | 三种完全一样 | `#060606`（当时设置：亮度 0、不透明度 80） |
| 系统 Acrylic（类型 3，`DWMSBT_TRANSIENTWINDOW`） | 三种完全一样 | `#1d1910`（当时设置：hue 41、sat 47、亮度 6、不透明度 90） |

- 用户的选择：系统 Acrylic 看起来更好。
- 用户当时的外观设置：`theme_hue 41`，`theme_saturation 47`，`theme_dark_lightness 6`，`sidebar_opacity 90`，`body_glass` 开，`accent_color #ec4899`。

## Requirements（已确认方向）

- R1：Windows 11（build ≥ 22621）上的暗色玻璃，改用文档化的系统背景 `DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW (3)`，不再使用未公开的 `SetWindowCompositionAttribute` accent 4。配套操作：关掉 accent，用 `DwmExtendFrameIntoClientArea` 把 margins 设为 -1，`DWMWA_USE_IMMERSIVE_DARK_MODE` 跟随主题。
- R2：低于 22621 的 Windows 保留现在的 accent 4 作为退路。
- R3：改在共享的窗口层：在 `vendor/gpui-pre-windows` 的 `WindowBackgroundAppearance` 里加一个对应的变体（或者调整 Blurred 在 Win11 上的实现），`theme::window_backdrop` 选用它。主窗口、quick composer、Mono 浮窗这些用到玻璃的窗口都要覆盖到。
- R4：切换主题（暗色玻璃 ↔ 亮色或不透明）时，正确撤销 R1 的设置：backdrop 设回 1，margins 恢复 0。
- R5：只改材质。不改任何默认外观值（theme_hue、saturation、dark_lightness、sidebar_opacity、body_glass 等），用户决定（2026-11-27）。
- R6：应用自己画的模糊（`sidebar_blur`，以及渲染器里的 backdrop scratch）是在自己的画面上取样，和系统材质无关。改完后要确认它们在系统 Acrylic 下效果不变。

## 待验证的假设（按优先级）

0. **H0（证据最强）**：背景色随窗口后面的内容变化，见上方的截图证据。可以这样验证：把一个纯白窗口和一个纯黑窗口分别放在 Monoptah 正后方，对比背景色。

1. **H1：失焦或重新激活时，有一帧（或几帧）以透明清屏后没有画出根背景**。可能是在设备恢复或 swapchain 重建期间，一个空场景被 present 了出去。表现 A 就是 acrylic 透出来；表现 B 是 DWM 在某些状态下把失效的 acrylic 退化成了浅色。
2. **H2：DWM 在窗口失焦时停掉或降级了 accent state 4 的 acrylic**，导致背后的东西直接透过 20% 的透明度显示出来。这一条解释不了"纯白"，除非根背景同时也没画出来。
3. **H3：设备丢失后的恢复**：新的 swapchain 在下一次强制绘制之前一直是空的。

## 需要先拿到的证据（修复之前）

- 出问题时的截图（表现 A 和表现 B 各一张），连同窗口后面是什么应用一起记下来。
- 把 Sidebar opacity 调到 100、关掉 body glass，分别切换应用试一试，看还会不会出现。
- 换成 Focused 或 Classic 布局，看是否同样出现，以此判断和 Tree 有没有关系。
- 跑一个 Native Dev 构建，把 `handle_gpu_device_lost`、`skip_draws` 的进入和退出、`WM_ACTIVATE`、以及每帧 present 时场景是否为空，都临时打到 `gpui.log`（warn 级别），复现一次后读日志。

## Acceptance Criteria

- [ ] Windows 11 上，用白、黑、左白右黑背景板测试（`backdrop-test.ps1`），暗色玻璃的主区域颜色在三种情况下一致。
- [ ] 实际切换应用 30 次（失焦、Alt+Tab、点击任务栏），背景色没有明显跳变。
- [ ] 暗色玻璃 ↔ 亮色 ↔ 不透明来回切换后，backdrop 和 margins 状态正确，没有残留的透明区域或白边。
- [ ] Windows 10（或模拟 build < 22621）仍然走 accent 4，外观和现在一样。
- [ ] macOS 和 Linux 没有变化。


## 结论（2026-12-01）

不做了。Dropped 2026-12-01 by user decision: not doing the system Acrylic switch. Unfinished WIP (9 files, +192/-40, uncommitted) remains in .worktrees/window-unfocus-white.
