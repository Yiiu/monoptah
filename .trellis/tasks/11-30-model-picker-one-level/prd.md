# 模型选择器改成一级：顶部 provider tab + 底部设置

## 目标

在 Native 会话输入框里点 Model 按钮，直接看到模型列表，一次点击就能换模型；同一个弹窗底部就能调当前模型的 Effort、Fast 等设置。不用再先进入“Model and settings”菜单、再点最后一行“Model”展开二级 flyout。

## 背景

- 现在的路径：Model 按钮 → “Model and settings”菜单（Fast、Effort、Service Tier、Thinking、各模型 controls，最后一行是 Model）→ 点 Model 行才展开 flyout（左侧竖排 provider 栏 + 搜索 + 列表）。入口：`crates/monocode-gpui/src/conversation.rs` 的 `ComposerMenu::Model`；列表：`crates/monocode-gpui/src/pickers.rs` 的 `ModelList`。
- 参考了用户提供的截图（顶部 tab、搜索、带快捷键和星标的平铺列表、底部 Effort 滑杆）。
- 界面稿在本任务的 `mockups/`（说明见 `mockups/README.md`）。选择过程记录在本机画板 `artboard/native-model-picker`。实现以 `mockups/` 为准；与 `design.md` 冲突时以 `design.md` 为准。
- 只改 Native（GPUI）。Tauri 的 `ModelPicker.tsx` 不动（Tauri 发布已暂停）。

## 已定的选择

| 编号 | 问题 | 选择 |
| --- | --- | --- |
| Q1 | 打开时停在哪个 tab | 当前模型所在 provider 的 tab；保留收藏 tab |
| Q2 | 数字快捷键 | `secondary-1..9`（macOS 是 ⌘，其他是 Ctrl）仅在弹窗打开时生效，选当前列表第 N 个可选行 |
| Q3 | 搜索范围 | 有输入时跨所有可见 provider 搜索，结果带 provider 图标 |
| Q4 | Effort 放哪 | 放进弹窗底部的滑杆；“Model and settings”菜单里的设置行去掉 |
| Q5 | `+`（自定义模型）和 ⚡ | 不做 `+`；⚡ 就是现有的 Fast 开关，放底部 |
| Q6 | 点 Model 按钮打开什么 | 直接打开模型选择器，去掉“Model and settings”这一层 |
| Q7 | 底部放哪些设置 | 头部一行：Effort/Reasoning 当前值、Fast、重置；下面是滑杆；Thinking、Service Tier、各模型 controls 是底部的小 chip |
| Q8 | provider tab 方向 | 顶部横排，只显示已安装、未隐藏的 provider（当前 provider 总是显示） |
| Q9 | 切 tab | 点击才切，不再悬停切；`ctrl-tab` / `ctrl-shift-tab` 切换 |
| Q10 | 范围 | 只改 Native；`ModelList` 的其他使用处一并换成新布局，没有设置的地方不显示底栏 |
| R1 | 选完模型后 | 弹窗保持打开，Esc 或点外部关闭 |
| R2 | 列表高度 | 固定（约 8 行），切 tab 时底栏位置不跳 |

## 要求

| 编号 | 需求 |
| --- | --- |
| M1 | 输入框的 Model 按钮（左键）直接打开模型选择弹窗。弹窗锚在按钮上方。“Model and settings”菜单不再出现。右键 Model 按钮和 `App: Switch Model`（Cmd+.）仍打开“Recently used models”菜单，不变。 |
| M2 | 弹窗从上到下：provider tab 行、搜索框、模型列表、设置底栏（当前模型有设置时）。tab 行第一个是收藏（星标），然后是各 provider 图标；选中 tab 有背景和强调色下划线。 |
| M3 | 打开时停在当前 provider 的 tab，高亮当前模型。点击 tab 切换；`ctrl-tab` / `ctrl-shift-tab` 循环切换。悬停 tab 不再切换。 |
| M4 | 搜索框打开即获得焦点。输入不为空时搜索所有可见 provider（不只当前 tab）：结果每行带 provider 图标，tab 行变暗且无选中态，右侧显示 “All providers · N”。尚未加载目录的 provider 在输入时开始加载，加载完成后结果自动补上。清空（含清除按钮）后回到原来的 tab。 |
| M5 | 列表行：名称（附加说明如 “1M context”、Default 实际指向的模型名以次要色显示）、当前模型的强调色对勾、数字快捷键提示、收藏星标。收藏 tab 和搜索结果的行前显示 provider 图标，不再用 “Claude · ” 前缀。快捷键提示只在高亮行、鼠标在列表上或按住修饰键时显示。 |
| M6 | `secondary-1..9` 在弹窗打开时选中当前列表第 N 个**可选**行（不可选的行不占编号）；不会触发全局的同名快捷键。↑↓ 移动高亮，Enter 选中，Esc 关闭。 |
| M7 | 选中模型后弹窗保持打开，底栏立即换成新模型的设置。换 provider 时现有的 handoff、设置重置等逻辑照旧。 |
| M8 | 底栏只显示当前模型支持的设置：有 efforts 时显示头部行（标签 Effort，Codex 为 Reasoning；当前值用强调色，未设置时显示 “Default” + 模型默认档位）和分档滑杆（每档有刻度文字）；模型支持 Fast 时头部有 Fast 开关；Thinking、Service Tier、各模型 controls 以 chip 显示（开关类点一下切换，选择类点开一个小菜单）；重置按钮把这些设置恢复为模型默认值，没有改动时禁用。全都没有时不显示底栏。滑杆可用鼠标点击、拖动，也可以用 ←→ 键调整。 |
| M9 | 底栏修改的设置和原来菜单里的设置走同一条保存路径，效果与原菜单完全一致（包括 remote session 对 effort key 的限制）。 |
| M10 | `model_controls = "beside"` 时底栏不显示（设置留在工具栏 pill），列表部分相同。 |
| M11 | 回合进行中不能换 provider 时：其他 provider 的行变灰、不可选、不占数字编号；列表顶部显示提示 “Wait for the current turn to finish before switching providers”。cloud session 只显示本 provider 的 tab。 |
| M12 | 加载中、加载失败（带 Retry）、无匹配、无收藏（“No favorite models”）的空态都在固定高度的列表区内显示。 |
| M13 | 复用 `ModelList` 的其他地方（automations、monos 面板、workflows inspector、emoji import、quick composer、mono 会话的模型弹窗）换成同样的顶部 tab 布局，它们不显示设置底栏，行为（选中后是否关闭）保持各自现状。原来的左侧竖排布局删除。 |
| M14 | 视觉与现有 Native 一致：弹窗用共享的 popover 外框，颜色全部来自主题（深浅色都正确）。所有交互元素有 id、Role 和英文 aria label；滑杆有 aria value text。 |

## 验收

- [ ] **M1** 点 Model 按钮一次就看到模型列表；右键和 Cmd+. 仍打开最近使用菜单。
- [ ] **M2/M3** 打开时停在当前 provider tab，当前模型被高亮；悬停其他 tab 不切换；`ctrl-tab` 切到下一个 tab，且不触发窗口级的 `ctrl-tab`。
- [ ] **M4** 在 Claude tab 输入 “gpt” 能看到 Codex 的模型（带 Codex 图标）；清空后回到 Claude tab。
- [ ] **M5** 收藏 tab 的行显示 provider 图标和模型名，没有 “Claude · ” 前缀。
- [ ] **M6** 在收藏 tab 按 `secondary-2` 选中第二个收藏；弹窗打开时 `secondary-1..9` 不切换会话。
- [ ] **M7** 选中模型后弹窗仍在，底栏显示新模型的设置；Esc 关闭并把焦点还给输入框。
- [ ] **M8** Opus：拖滑杆到 Max，pill 显示 Max；点重置回到 Default；Haiku 这类没有设置的模型没有底栏。Codex：Reasoning 标签、Fast、Tier chip 都在。
- [ ] **M9** 用底栏改 Effort 和用旧菜单改的结果相同：设置被保存，重新打开会话后仍在。
- [ ] **M10** `beside` 模式下没有底栏，工具栏 pill 照旧。
- [ ] **M11** 回合进行中，其他 provider 的行不可选且有提示。
- [ ] **M13** quick composer、automations 等处的模型列表是顶部 tab 布局且仍能正常选模型。
- [ ] 相关 GPUI 测试更新并通过（断言用新 id，不放宽断言）；`cargo fmt`、`cargo nclippy -D warnings` 通过。

## 不做

- Tauri `ModelPicker.tsx`。
- 自定义模型 / 添加 provider（参考图右上角的 `+`）。
- 全局（弹窗未打开时）的模型快捷键。
- “Recently used models” 菜单的改动。
