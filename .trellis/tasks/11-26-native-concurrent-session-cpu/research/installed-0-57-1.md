# 0.57.1 实机 CPU 采样

在 macOS arm64 上核对了运行进程和安装二进制的 Mach-O UUID，运行版本为 0.57.1。CPU 为用户态与内核态累计时间的差值，100% 对应一个逻辑核。实时占用在不同测量窗口里有明显变化。

| 窗口 | 观测 |
| --- | --- |
| 15 秒进程计数 | Monoptah 主进程平均 64.2%，单秒最高 128.1%。持续存在的会话子进程合计约 4.8%。 |
| 12 秒线程计数 | 主进程平均 34.7%，主线程约 18.7%。 |
| 12 秒密集子进程计数 | 主进程平均 26.8%。至少观察到 19 个新 Git 子进程，约每 2 秒一批。短命进程可能在采样间隔间退出。 |

两次线程堆栈都出现 `TranscriptView::patch_view`，分别占该次主线程的 24/464 和 65/596 个栈样本。一段还出现 GPUI 窗口绘制及布局，后台线程分别出现 `FileEditor::refresh_git → scm::diff_files` 和 `publish_then_flush`／SQLite。栈样本包括等待时间，可用于辨别调用路径。SQLite 锁等待、持锁时长与实际 CPU 要在回放中分别记录。

发布版后缀更新仍会进入 `rebuild_rows_with_reply`。里面有重新收集活动阶段和构建消息索引的步骤，`index_messages` 遍历已投影行及消息。实时接收器从每个会话的更新队列调用 `patch`，此处没有按可见性跳过投影的分支。可见性变化会收尾动画并处理滚动位置。各段在并发负载里的贡献需实测。[发布版聊天补丁](https://github.com/Yiiu/monoptah/blob/9680954dcfa073abdab4d8afd71f80e310c8a4f3/crates/monocode-gpui/src/transcript.rs#L3265) · [消息索引](https://github.com/Yiiu/monoptah/blob/9680954dcfa073abdab4d8afd71f80e310c8a4f3/crates/monocode-gpui/src/transcript.rs#L4574) · [更新接收](https://github.com/Yiiu/monoptah/blob/9680954dcfa073abdab4d8afd71f80e310c8a4f3/crates/monocode-gpui/src/conversation.rs#L1800)

发布版可见编辑器仍每两秒触发仓库级 `diff_files`，与现场 Git 峰值节奏吻合。本任务接手单文件 Git 刷新及节拍降档候选。编辑器场景先独立复验，多会话核心回放关闭编辑器以隔离变量。[发布版编辑器轮询](https://github.com/Yiiu/monoptah/blob/9680954dcfa073abdab4d8afd71f80e310c8a4f3/crates/monocode-gpui/src/file_editor.rs#L275) · [继承记录](resource-usage-handoff.md)
