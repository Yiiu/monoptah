# 界面稿

主题：用户自定义的暖棕 + 粉色强调（不是默认主题）。实现时颜色全部取自主题，不要把这些色值写进代码。

| 文件 | 内容 |
| --- | --- |
| `main.png` | 点 Model 后的一级弹窗，锚在输入框的 Model pill 上方；底栏为 Opus 的 Effort 滑杆 + Fast + 重置 |
| `search.png` | 跨 provider 搜索 “5.5”：tab 变暗，右侧 “All providers · 10”，行带 provider 图标 |
| `fav.png` | 收藏 tab：行带图标，数字快捷键提示，已收藏星标常显 |
| `codex.png` | Codex 模型：标签为 Reasoning，Fast 开启，Service Tier chip |
| `busy.png` | 回合进行中：其他 provider 的行变灰，顶部提示 |
| `html/` | 可交互的原稿（`picker/main.html`、`picker/state.html`，共用 `picker.js`、`picker.css`、`../tokens.css`）。图标用 `<ryugi-icon>`，脱离 Artideck 打开时图标不显示，布局和尺寸仍可参考 |

界面稿与 `design.md` 冲突时以 `design.md` 为准。稿里的模型名（例如 GPT-5.5-Codex、Kimi K3）是演示用的，真实列表来自各 CLI。
