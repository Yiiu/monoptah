# 11 月 29 日多个 Claude Code 会话卡住

## 排查目标

用 Monoptah、Claude Code 和本地转发代理三方记录，定位本次故障最后可证实的阶段。以下为北京时间，宿主版本为 Monoptah Native 0.59.0。

## 现场记录

| 项目与宿主会话 | 11 月 29 日宿主记录 | Claude 会话和宿主检查点 |
| --- | --- | --- |
| dino-rogue · `facecd91` | 16:01:20、16:04:29 两次保存了用户消息、模型回执和空助手行，均无回复或工具行。16:13 复查时仍有本轮的宿主 PID，旧的中断时间早于本轮开始。 | Claude 会话 `4f779794` 最后更新于 11 月 28 日 16:28:42。该会话检查点最后更新于同日 16:28:46。 |
| Youzirou · `53f92d44` | 16:02:15、16:04:33 两次出现相同记录。后一轮于 16:09:39 标记中断，历时 5 分 6 秒。 | Claude 会话 `b00b11e4` 最后更新于 11 月 28 日 19:12:35。该会话检查点最后更新于同日 19:05:07。 |
| monoptah · `d0ef4d50` | 同账号、同模型 Opus 5.5 的会话产生文本和工具调用，16:08:22 开始的一轮于 16:08:47 完成。 | Claude 会话 `aadf650e` 当天持续有新记录，宿主在 16:04:27 写入了检查点。 |

16:04:21 宿主重新启动。两个受影响的会话在重启前后各出现一次同样的现象。核对本机 reclaude 两个账号的项目会话目录时，两个项目当天都没有新主会话文件。16:11 观察到的活跃 Claude 进程指向对照会话。

转发层在 16:04:24 和 16:04:29 两次报告前一守护进程未正常退出。16:06:20 至 16:07:14，reclaude 向远端网关发起的 POST 出现 6 次 TLS 握手超时和 1 次 EOF。这些日志没有会话 ID。错误与第二轮等待时间重叠，第一次卡住早于这组超时。

## 诊断与后续验证

四次发送最后都能确认到宿主保存了发送回执，随后没有可关联的 Claude 输入或输出记录。0.59.0 的普通本地发送路径先读取宿主历史并保存回执，再准备项目检查点、启动或复用 Claude。见 `80e72bb7:crates/monocode-gpui/src/runtime.rs` 第 280、340、690–704 行。两个项目都缺当天的检查点，优先排查回执保存后、调用 Claude 前的准备工作。该路径允许部分检查点错误被忽略，单凭缺文件不能判定线程阻塞在 Git，也不能断定没有发起网络请求。

宿主在 Windows 上缺少能区分上述阶段的日志。此版本的 Stop 要等后台工作线程回传结束事件，若收不到，界面会持续等待。该机制解释了卡住后难以恢复的原因。本次最初停在哪一步仍未确定。

沿用同级任务 `11-28-windows-turn-log`。对同一轮记录回执落盘、获取检查点锁、检查点结束或出错、Claude 启动或复用、请求写入、首个返回事件和退出。复现时用同一个轮次 ID 找到最后完成和下一个未完成的阶段。`11-28-stop-always-recovers` 负责停止后的恢复。

## 复核依据

- 宿主数据库在 `%APPDATA%/com.monoptah.desktop`。从 `monocode.db` 核对会话、消息和模型回执，从 `monocode.db.gpui.sqlite3` 核对本轮起止及 owner PID。旧轮的结束时间可能仍保留，须与开始时间一起判断。检查点在同目录的 `checkpoints/<handle>/turn-review.json`。
- Claude 会话在 `~/.rec/claude/accounts/<account>/config/projects/<project>/<provider-session-id>.jsonl`，转发记录在 `~/.rec/logs/daemon.log`。

## 验收

- [x] 用宿主和 Claude 两端记录核实两条异常会话，找到同时段成功的对照。
- [x] 核实网络故障时间，注明归因的证据边界。
- [x] 记录现有版本最后可证实的阶段和下一次复现所需的观测点。
- [x] 待有逐轮证据后，定位第一次阻塞的具体调用。未复现，按下文「12 月 4 日复查」结案，再出现时重开。

## Stop 修复复核

截图标题与 Youzirou 会话 `53f92d44` 一致。截图中的 5 分 6 秒与旧轮起止记录相符，无法据此推算按下 Stop 的时间。运行中的 Native 0.59.0 包含 `80e72bb7`（PR #28），解决 Wire 释放时因后代进程仍持管道而阻塞的问题。为界面增加停止期限的代码在 PR #39 的 `bf8287f7`，复核时该 PR 仍开放。0.59.0 未包含该提交。

在 Windows 上运行与候选源码匹配的测试程序，10 项界面与运行时测试、3 项核心测试通过。覆盖及时确认停止、工作线程不返回后的恢复、过期更新、准备阶段取消、Windows 孙进程持有管道等情形。候选代码的首次期限为 10 秒，已进入收尾阶段的工作线程另有 60 秒。相关界面测试用记录会话 ID 代替真实进程回收。截图中 Stop 前已排队的消息在正常停止后也可以保持暂停。

| 优先级 | 候选实现中的触发条件与影响 | bf8287f7 位置与回归验证 |
| --- | --- | --- |
| P1 | 项目检查点里的 Git 命令无期限等待，旧线程会持有应用共用的锁。界面可退出停止状态，后续轮次仍会在启动 Claude 前等待同一把锁。 | `runtime.rs:783` 与核心 `checkpoint.rs:945`。让测试用 Git 子进程持续阻塞，停止后验证另一个本地项目能越过检查点。 |
| P1 | 本机观察到多个会话连接同一个 reclaude 守护进程，而它位于其中一个启动器的进程树内。强制回收该启动器的整棵树会同时中断其他会话的代理连接。 | `conversation.rs:3552` 与核心 `process.rs:103`。以两个测试客户端共享同一代理验证停止作用范围。 |
| P1 | 如果工作线程在写入提示前卡住，界面已有提示，数据库行数较少。恢复只考虑数据库行数较多的情形，下一轮按较短的历史位置更新，可能覆盖上一条提示。行数相同的已落盘文本变更也会遗漏。 | `conversation/history.rs:259`。强制 Stop 后让下一轮实际写出首批消息行，再核对界面与数据库。 |
| P2 | 停止期间若追加消息已被接收并落库，但界面错过确认，停止收尾会把它标成失败。恢复只读历史行，未核对已投递的消息 ID，用户点击重试可能重复发送。 | `conversation.rs:2149` 与 `conversation/history.rs:243`。让确认晚于 Stop，检查重试入口和实际投递次数。 |

以上为对候选代码的审查，现场数据不足以从这些路径中选定今天故障的起因。

## 修复进入 PR #39

提交 `8aaeaed8` 和 `bf289796` 已推送至 [PR #39](https://github.com/Yiiu/monoptah/pull/39)。本地 Stop 能中止 Git 检查点及其子进程。后续发送若再次碰到同一个阻塞过滤器，准备检查点的总预算为 30 秒。超过预算后记录本轮无法撤销，再继续发送；若无法安全记录状态，或同一工作区正在恢复文件，界面报告错误。

Windows 强制停止 reclaude 启动的会话时，只回收该会话的启动器、Claude CLI 和 CLI 的子进程，保留共用代理。恢复历史时补齐未写入的提示和附件，读取已写入的同一行更新，并按消息 ID 核对已接收的追加消息。实测使用临时会话和临时仓库。

在禁用外网的 Windows Sandbox 内另外运行了本机 Claude Code 2.1.331.0。回环 API 故意挂起 A 的请求，B 仍收到回复。A 确认 `interrupt` 后测试服务观察到旧请求断开。回收 A 后，B 以原进程收到第二条回复，A 用 `--resume` 恢复原会话后也收到下一条的成功回复。此项独立验证 CLI 协议和恢复，回复由本机测试服务生成。

最终提交 `e055e032` 增加一次有界的历史读取重试。已按发送的消息会等恢复成功再投递一次。Windows 上 27 项界面、运行时和轮次测试通过，最终端到端用例另行连续运行 5 次均收到回复。核心进程、检查点及追加消息测试 69 项通过，4 项 Codex Stop 测试通过。单独运行的 Windows `@today` 附件路径断言在原基线和本次均失败。原始现场缺少同一轮的阶段日志，故障首次等待的位置仍待确认。

[最终 CI](https://github.com/Yiiu/monoptah/actions/runs/46245011841) 已通过，包含 Linux、Windows 核心测试、三个 Linux 界面测试分片，以及 Windows 编译检查和 Linux Clippy。Linux 代码检查作业首次下载系统依赖失败，重跑后通过。

## 下次复现时的现场记录

PR #39 的 `b98268f6` 增加了 Windows 本地轮次日志。发行版位置为 `%APPDATA%\com.monoptah.desktop\gpui-hangs\native.log`，轮转前的日志在同目录的 `native.log.1`。按点击发送时的时间定位 `turn_start`，用同一 `turn=` 串联后续阶段。

Windows 隔离测试在 Git 过滤器卡住时从文件中读到了 `checkpoint_acquired`，随后同轮出现 `stop_requested` 和 `forced_stop`。测试保留坏过滤器重发，日志显示 `checkpoint_skipped`。独立 Claude 协议测试进程读完提示后暂缓回复，此时文件已有 `prompt_written`；释放回复后才出现 `first_response`。冷启动收到的 `first_frame` 可以只是初始化握手。写入本机进程的管道只能证明本机写入成功，无法独立证明远端模型已经接收。

## 11 月 29 日合入验证

PR #39 已于北京时间 20:11 合入 main，提交为 b22afede。Windows 界面回归在另一个 Claude 进程等待回复时触发强制 Stop，并对协议输入逐条计数。下一条消息携带原会话 UUID，只收到一次。该用例又连续独立运行三次，均通过。Git 检查点与 Stop 的最终 CI 通过。[PR #39](https://github.com/Yiiu/monoptah/pull/39) · [CI](https://github.com/Yiiu/monoptah/actions/runs/46253872999)

独立实验使用 Windows 实装 Claude Code 2.1.331、临时配置和本地模拟模型服务。正常中断与无回执强制终止各做一次，命令行以原 UUID 恢复，服务端收到的新消息各一次。两个实验中，旁边的会话均用原进程继续回复。Claude 恢复了上一轮已完成的对话，未完成的半段输出没有进入恢复请求。

PR #35 已于北京时间 20:51 合入 main，提交为 0ff013b3。组合回归通过 SQLite 拒写完整 Claude 回复，验证强制 Stop 后界面仍能显示回复，恢复写入后重新打开数据库仍有两问两答。第二条消息在 CLI 输入流里只出现一次，使用原 UUID。连续两次 Stop 的测试验证了未发送的消息保留一次明确重试，后来编辑的草稿仍可继续使用。[PR #35](https://github.com/Yiiu/monoptah/pull/35) · [CI](https://github.com/Yiiu/monoptah/actions/runs/46263427672)

PR #37 已于北京时间 21:02 合入 main，提交为 c9e1f5f9。最终 GitHub CI 通过。Windows 组合用例覆盖失败回执后重启、草稿暂时阻塞、旧报告的顺序，以及回复仍待保存时报告完成和原回复正文。[PR #37](https://github.com/Yiiu/monoptah/pull/37) · [CI](https://github.com/Yiiu/monoptah/actions/runs/46264488944)

## 11 月 30 日 Windows 实装复测

本机运行的 0.61.0-preview.1 与 c9e1f5f9 打包的二进制校验值一致。08:50 的 Claude 轮次在消息写入 CLI 后收到 Stop，275 ms 后进程退出，1,703 ms 后整轮结束。现场日志截至 09:04 未出现该 Claude 会话之后的新轮次。

08:50:59 的 Codex 轮次在 08:51:11 开始等待 Git 检查点，30.03 秒后放弃等待；期间没有 checkpoint_acquired。启动 Codex 后，其原生会话记录于 08:51:41 开始任务，08:51:49 已记录助手响应，09:04:44 完成；应用日志于 09:04:45 标为 completed。应用当前仅在 Claude 的协议分支记录 prompt_written 和 first_response，因而不能用这两个字段的缺失判断 Codex 是否已开始执行。下一次诊断应记录 Codex 的 thread/start 或 thread/resume、turn/start 写入和回执、首个有效输出，并区分 Git 检查点锁的等待与持有。

诊断改动位于本地分支 codex/windows-codex-turn-diagnostics，提交 99f13526。Codex 记录 thread 启动或恢复、thread 就绪、turn/start 的写入与首个有效回执、首个当前轮输出。检查点预算在拿到锁前到期时记录 checkpoint_gate_timeout，并尽可能采样持锁操作及已持锁时长。后续两轮现场 Codex 均立即拿到锁，分别约 4 秒和 2.9 秒完成快照。原 Claude 会话绑定未变，仍未观察到 STOP-1130 或任何续发轮次。

Windows 回归 58 项核心测试通过、2 项忽略，8 项界面及运行时测试通过。初次 Git 索引测试在系统临时目录出现 unable to write new index file，改用独立临时目录后整组通过。未签名的 0.61.0-preview.2 x64 安装包已解包核对版本与载荷 SHA-256。安装包位于 D:/monoptah-windows-diagnostics-99f13526/installer/MonoptahNative_0.61.0-preview.2_x64-setup.exe。

## 12 月 4 日复查

本机 `%APPDATA%\com.monoptah.desktop\gpui-hangs\native.log` 覆盖 11 月 30 日 08:50 至 12 月 4 日 09:26，共 206 轮，涉及 Claude 和 Codex 多个会话。除复查时仍在运行的 3 轮外，其余 203 轮都有 `turn_ended`。10 次 `stop_requested` 都在 0.4 至 3.2 秒内收尾，没有 `forced_stop`。`checkpoint_skipped` 共 7 次，都在 11 月 30 日（08:51 一次，11:38 至 11:45 六次），等锁 30 秒后继续发送，均正常结束。慢的首个回复（`prompt_written` 到 `first_response` 最长约 237 秒）随后都收到了回复。

阶段日志上线后，11 月 29 日的现象没有复现，第一次阻塞的具体调用无法再定位。观测点已覆盖回执落盘、检查点锁、Claude 启动或复用、提示写入、首个回复和退出。再次出现时，用卡住那一轮的 `turn=` 找最后完成的阶段，重开本任务。回复开始后的静默提示由 `11-28-silent-turn-hint` 跟进。
