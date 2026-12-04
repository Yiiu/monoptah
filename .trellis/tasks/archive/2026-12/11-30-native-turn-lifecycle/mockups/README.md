# 界面稿源文件

画板 `artboard/native-turn-lifecycle`「发送与恢复」页的源文件，对应本任务 `design.md`「界面和发送语义」那张表。只用来对照界面，组件用 GPUI 里已有的部件。

| 文件 | 内容 |
| --- | --- |
| `chat.html` | 一次发送从准备到收尾的各个状态，以及 Stop 的三种终态。脚本里的对象 `S` 每个键是一个状态：`git`、`written`、`silent`、`reply`、`saving`、`skipped`、`stopping`、`stopped`、`undelivered`、`unconfirmed`。单独打开时显示 `git`；要看其他状态，把文件里 `S[P.state] || S.git` 的 `S.git` 临时改成对应的键，或者直接读 `S` 里的文案和说明 |
| `diagnostics.html` | 点「复制诊断」后，剪贴板里的时间线长什么样 |
| `tokens.css` | 颜色。深色值取自用户自定义主题，不是默认主题 |

长等待原因的显示位置：本任务先放在输入框底栏现有的状态文字位置；`11-30-composer-redesign` 合入后，改由输入卡顶部的状态行显示。`<ryugi-icon>` 是画板工具的图标标签，单独打开时不显示。
