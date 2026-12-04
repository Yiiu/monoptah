# 实施计划

先读：`prd.md`（需求和验收）、`design.md`（结构和改动点）、`mockups/README.md`。规则见 `CLAUDE.md` “Developing the native app”：所有改动做完再一次性跑 fmt、clippy 和相关测试，不要每改一点就跑测试。

## 准备

- [x] 从 main 开分支 `feat/native-model-picker-one-level`（在 worktree 里做的话先复制 `crates/monocode-gpui/target` 作为缓存，Windows 上可按本机设置共享 `CARGO_TARGET_DIR`）。
- [x] 重新确认 `design.md` 里的行号。

## 步骤

1. [x] **ModelList 单一布局**（`pickers.rs`）：删竖排 `render`，以 `render_quick` 为基础合并；tab 固定尺寸、下划线、去掉悬停切换；初始 tab 总是当前 provider，停用 `model_picker_tab` 的读写。
2. [x] **行与搜索**：收藏行去前缀加图标、次要文字、星标显隐、强调色对勾；query 非空时跨 provider 生成条目并触发 `discover`；搜索态的 tab 行、`All providers · N`、清除按钮、“Loading …” 行。
3. [x] **快捷键**：`key_context("ModelList")`；`PickModelRow(n)`、`NextModelTab`、`PreviousModelTab` 动作及在 `shell.rs` 的绑定；编号只数可选行；提示标签与修饰键显示；回合进行中的提示行。
4. [x] **共享滑杆**：把 `quick_composer.rs` 的 `effort()` 中的滑杆抽成共享函数，quick composer 改用它。
5. [x] **composer 一级弹窗**（`conversation.rs`、`conversation/mono.rs`、`conversation/accounts.rs`）：删 `ComposerMenu::Model` 菜单分支和 Flyout；所有入口改走一级弹窗；popover 宽 340、高度随内容；选中后不关闭；Esc 关闭并还焦点。
6. [x] **设置底栏**：`mono_model_options` 的逻辑拆成结构化数据；渲染头部行、滑杆、chip（选择类用 `menu_popover` 小菜单）、重置；全部经 `menu_choice` 保存；beside 模式不渲染。
7. [x] **其他宿主**：automations、monos 面板、workflows inspector、emoji import、quick composer 用新布局后检查尺寸，选中后的关闭行为保持原样。
8. [x] **测试**：按 `design.md` “测试”一节更新旧断言、补新测试。

## 验证（全部改完后一次）

在 `crates/monocode-gpui` 里：

```bash
cargo fmt --all
cargo nclippy -p monocode-gpui --all-targets -- -D warnings
cargo ntest -p monocode-gpui pickers -- --test-threads=1
cargo ntest -p monocode-gpui conversation -- --test-threads=1
cargo ntest -p monocode-gpui quick_composer -- --test-threads=1
cargo ntest -p monocode-gpui session_shortcuts -- --test-threads=1
cargo ntest -p monocode-gpui monos::tests -- --test-threads=1
cargo ntest -p monocode-gpui emoji_library -- --test-threads=1
```

只重跑失败的。直接读退出码，不要通过管道。

然后用 `npm run native:dev -- --detach` 看实际效果，对照 `mockups/*.png` 逐条过 `prd.md` 的验收（深色和浅色主题都看）。不要留下自己构建的 `.app`。

## 交付

- [ ] 给 reviewer 一份清单：`prd.md` 的 M1–M14 每条对应的改动（`file:line`）和测试。
- [ ] PR 标题：`feat(native): open the model picker in one step with settings below the list`，正文填满 `.github/pull_request_template.md`。
- [ ] 回滚点：整个 PR 可以单独 revert，偏好格式不变。
