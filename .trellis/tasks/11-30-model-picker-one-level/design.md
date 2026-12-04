# 设计：一级模型选择器

范围：只改 `crates/monocode-gpui`。`monocode-core` 不改（目录、`Model` 字段都够用）。行号是写这份设计时（main `e3998324`）的位置，动手前重新确认。

## 现状（要先读的代码）

| 位置 | 是什么 |
| --- | --- |
| `conversation.rs:3001` `toggle_menu` | `ComposerMenu::Model` 且 `model_controls == "beside"` 时走 `toggle_mono_models`，否则建“Model and settings”菜单 |
| `conversation.rs:3207-3260` | 旧菜单：`mono_model_options()` 的设置行 + 一行带 `Flyout{ModelList}` 的 “Model” |
| `conversation/mono.rs:1011` `toggle_mono_models` / `:1050` `model_list_popover` / `close_mono_models` | **beside 模式已经是一级弹窗**：popover 锚在 `model_anchor`，直接放 `ModelList`。本任务把它变成所有模式的唯一路径 |
| `conversation/mono.rs:596` `mono_model_options` | 由当前模型生成 Effort / Fast / Tier / Thinking / controls 的 `MenuAction`，含排序规则 |
| `conversation.rs:~2631` `menu_choice(id)` | 处理设置 id：`effort:<v>`、`fast`、`tier:<v>`、`model-setting:<json>`、`model-toggle:<key>`、`thinking`，然后 `save_settings` |
| `conversation.rs:2856` `apply_model_pick` | 选中模型，返回是否应关闭；含换 provider 的 handoff 和设置重置 |
| `pickers.rs:455-1450` `ModelList` | `render`（左侧竖排，删除）和 `render_quick`（顶部 tab，作为新布局的基础） |
| `quick_composer.rs:1638` `effort()` | **现成的 Effort 底栏**：标签、Fast、重置、滑杆（`Role::Slider`、`AnchorSlot` 量轨道宽度、刻度）。抽成共享组件 |
| `shell.rs:257-305` | 全局 `{modifier}-1..9` → `ActivateTab`，`ctrl-tab` → `NextTab` |

## 结构

```
Popover("composer-models", Anchor::Slot(model_anchor), Side::Top)
├── ModelList（Entity，顶部 tab + 搜索 + 固定高度列表）
└── 设置底栏（Conversation 自己渲染的元素，只在非 beside 且当前模型有设置时）
```

- 底栏由 `Conversation` 在 `model_list_popover` 里直接渲染（`cx.listener` 调 `menu_choice`），而不是放进 `ModelList`：设置属于会话，`ModelList` 还被 6 个没有设置的地方复用。状态每帧从 `model_info()` / `self.settings` 读，自然是最新的。
- popover 不再给固定 `height(442.)`，改为内容高度：tab 44 + 搜索 40 + 列表固定 272 + 底栏（0 到约 120）。宽度 340（mockup 的宽度；比 310 多出的空间给快捷键提示）。
- `ComposerMenu::Model` 分支、旧的 `Flyout` 用法删除。`toggle_menu(ComposerMenu::Model)` 的所有调用（`conversation.rs:3281`、`:3682`，`accounts.rs:487`，`mono.rs:1228`）改为调用一级弹窗的开关（建议把 `toggle_mono_models` 改名为 `toggle_model_picker`，`mono_ui.models` 可以保留位置）。`aria_expanded`（`conversation.rs:3680`）和 `mono.rs:1155` 的 `models_open` 判断同步改。
- `ComposerMenu::Recent`、右键、Cmd+. 不变。

## 底栏

数据全部来自 `mono_model_options()` 已有的逻辑。把它拆成一个返回结构化数据的函数（例如 `model_settings(&self) -> ModelSettings { effort: Option<EffortSetting>, fast: Option<bool>, chips: Vec<Chip> }`），旧的 `MenuAction` 版本若再无调用者就删除；beside 模式的 pill（`mono_setting_menu`）继续用它原来的数据，不要改坏。

- **头部行**：`Effort`（Codex 为 `Reasoning`，沿用 `effort_setting_label`）+ 当前值（强调色；未设置时为 “Default” + 次要色的默认档位名）；右侧 Fast 开关（模型 `fast` 时）和重置按钮。
- **滑杆**：从 `quick_composer.rs` 的 `effort()` 抽出共享函数（放 `pickers.rs` 或新模块 `effort_slider.rs`），参数：档位列表、当前下标、是否为默认、轨道 `AnchorSlot`、回调。quick composer 改为调用它，行为不变。档位来自 `model.efforts`；若模型用 `controls` 表示 effort（`trigger_effort_label` 里那组 id），用该 control 的 choices，回调发 `model-setting:`。键盘：滑杆获焦时 ←→ 调档。
- **chip**：Thinking（开关）、Service Tier（选择）、其余 controls（开关或选择），顺序沿用 `mono_model_options` 的 sort key。开关类点一下发对应 id；选择类在 chip 上方弹出 `popover.rs` 的 `Menu`（`menu_popover`，锚在 chip 的 `AnchorSlot`），选项与旧子菜单相同。OpenCode 的 `agent` control 照旧跳过。
- **重置**：effort 清回默认、fast 关、tier 清空、thinking 清空、`model_settings` 中本模型 control 的键移除，然后 `save_settings`。没有改动时禁用。
- `model_controls == "beside"` 时不渲染底栏。

## ModelList 改动

1. **只留一种布局**：以 `render_quick` 为基础，删除 `render` 的竖排分支和 `quick` 字段带来的分叉（placeholder 统一为 “Search models”）。tab 行：`ModelTab::Favorites` + 可见 provider（过滤规则合并两套现有逻辑：remote 用 `remote_providers`，本地用 hidden/missing，当前 provider 总显示）。tab 不再 `flex_1` 拉伸，固定 32×32 左对齐；选中态加 2px 强调色下划线。删除 tab 的 `on_hover` 切换。
2. **初始 tab**：总是 `ModelTab::Harness(provider)`。不再读写 `Preferences::model_picker_tab`（字段保留以兼容已保存的偏好；`shell/picker_preferences.rs` 里对它的同步可以删除；`pickers.rs:183` 测试改掉）。
3. **跨 provider 搜索**：`entries()` 在 query 非空时遍历所有可见 provider，每个 provider 的条目按现有规则生成（不含 Default 行），再按 query 过滤。query 从空变非空时，对每个可见且未加载、未在加载中的 provider 调 `discover`（`discover` 自带去重；remote 一次拿全部）。加载中的 provider 在结果末尾显示一行 “Loading <Provider>…”。搜索时 tab 行降低不透明度、无选中态，右侧显示 `All providers · N`；搜索框右侧加清除按钮。
4. **行**：`ModelEntry` 增加 `kind` 图标显示条件（收藏 tab 或搜索中）和可选的次要文字（Default 行显示目录里 `default: true` 的模型名；名称里已有的信息不要重复拼）。收藏不再拼 `"{label} · {name}"`，aria label 保留 provider 名（如 “Claude Opus 5.5”）以免读屏歧义。星标改为常显已收藏、悬停显示未收藏（沿用 `render` 的做法）。当前模型的对勾用强调色。
5. **数字快捷键**：给 ModelList 根元素 `key_context("ModelList")`，在 `shell.rs` 注册绑定的地方加 `{modifier}-1..9` → `PickModelRow(n)`、`ctrl-tab` → `NextModelTab`、`ctrl-shift-tab` → `PreviousModelTab`，context 为 `"ModelList"`。GPUI 中更深的 context 优先，所以弹窗获焦时不会触发 `ActivateTab` / `NextTab`；在测试里验证这一点。编号只数 `enabled` 的行。提示用 `.kbd` 样式小标签（mac 显示 `⌘1`，其他 `Ctrl 1`），只在高亮行、鼠标在列表上或按住修饰键（`on_modifiers_changed`）时显示。
6. **Esc**：ModelList 发出 `ModelListDismissed`（或复用 popover 的 `on_dismiss`）让宿主关闭；composer 关闭后焦点回输入框（`close_mono_models` 已经这么做）。
7. **选中后**：`ModelPicked` 事件不变。composer 订阅里 `apply_model_pick` 返回 true 时**不再关闭**（R1）；其他宿主保持现状。
8. **回合进行中**：`switch_allowed == false` 时列表顶部加提示行（文案用现有的 “Wait for the current turn to finish before switching providers”），被禁的行不占编号。

## 兼容与风险

- **跨 provider 搜索会启动多个 CLI 查询目录**：只在用户开始输入时触发，结果有缓存（Claude 6 小时，其他 5 分钟）。若在没装的 provider 上报错，按现有 `errors` 处理，不弹错误，只在搜索结果中省略。
- **快捷键冲突**：如果 GPUI 的 context 优先级在 popover（deferred 绘制）里不按预期生效，退路是在 ModelList 上 `capture_key_down` 处理 `secondary-<digit>` 并 `stop_propagation`。两种做法都要有测试证明全局 `ActivateTab` 未被触发。
- **其他宿主**：automations、monos 面板（2 处）、workflows inspector、emoji import 原来用竖排 rail（宽 310 左右），换成顶部 tab 后高度构成变了，检查它们给的 popover/flyout 高度，必要时改成内容高度。
- **回滚**：一个 PR，单独 revert 即可；偏好文件格式不变。

## 测试

- 更新引用旧 id 的测试：`model-tab-*`（改为统一的 tab id 规则，例如 `model-tab-favorites`、`model-tab-<kind>`）、`quick-tab-*`、`model-star-*`、“Model and settings” 菜单相关断言（`conversation.rs` 测试、`monos/tests.rs`、`shell/session_shortcuts.rs`、`pickers.rs` 测试、`emoji_library/view.rs`）。
- 新增：打开即一级且停在当前 provider；悬停 tab 不切换；`ctrl-tab` 切 tab 且 shell 的 `NextTab` 未触发；跨 provider 搜索（用测试里注入的 catalogs）；收藏行无前缀；`secondary-2` 选第二个可选行且 `ActivateTab` 未触发；禁用行不占编号；选中后弹窗仍开；底栏随模型变化（有 efforts / 只有 Fast / 什么都没有）；滑杆改 effort 与 `menu_choice("effort:…")` 结果一致；重置；beside 模式无底栏；quick composer 的滑杆行为不变。
- 测试用 `secondary-` 按键，保持 Linux 可跑。
