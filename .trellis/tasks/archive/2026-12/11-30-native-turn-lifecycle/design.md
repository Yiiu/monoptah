# 本地 Chat 发送与恢复设计

## 采用的做法

- 参考 T3 Code，把「已接受发送请求」「代理已结束」「保存和检查点已收尾」作为独立事实。Monoptah 的运行时已经有 `TurnLease`、运行时 `Update`、SQLite 和回复恢复日志，可以在现有原生进程内表达这些事实。 [T3 Code 架构](https://github.com/pingdotgg/t3code/blob/main/docs/internals/01_architecture.md)
- 参考 Orca，把发送证据直接显示在消息行，进程重启后再用可靠回执或 provider 历史确认；有歧义就保持待确认。工作文件的隔离按实际 checkout 和路径范围处理。 [Orca Chat](https://orca.dev/docs/agents/native-chat) · [Orca Worktree](https://orca.dev/docs/model/worktrees)
- 布局参考 Orca 的输入框上方队列和逐条发送状态，以及 T3 Code 的输入区 Interrupt／Resume 与聊天末尾队列。套用交互位置和状态语义，使用 Monoptah 现有组件。 [Orca 输入区](https://orca.dev/docs/agents/native-chat#composer) · [T3 Code 队列](https://github.com/pingdotgg/t3code/blob/main/docs/user/composer.md#queued-messages) · [T3 Code 停止按钮](https://github.com/pingdotgg/t3code/blob/main/apps/web/src/components/chat/ComposerPrimaryActions.tsx#L145)
- 本方案采用阶段内复用现有机制、分 PR 发布的做法。全量事件溯源、独立执行服务器、调整 provider 帐号和 PR 流程可分别立项。

## 界面和发送语义

队列沿用输入框上方的消息卡片，发送中、未送达与重试贴在所属消息上，Stop 和继续发送沿用输入区的操作。等待超过短延时或需要用户处理时，才显示一句当前原因，例如「等待 Git 检查点」或「正在恢复 Claude」。原因先放在现有底部状态位置（`provider-status`），有原因时放开它在忙碌时隐藏的规则；`11-30-composer-redesign` 合入后改由输入卡顶部的状态行显示。双方只通过运行时进度快照 `TurnProgress { phase: TurnPhase, reason: Option<WaitReason>, since: Instant, diagnostics: bool }` 对接（字段可以增加不能改名），合入顺序不限，后合入的一方负责迁移显示位置。回复完成后只有收尾实际在等待时才显示保存提示。阶段时间线、精确耗时和锁细节写入 Windows 日志，长等待或失败提示提供「复制诊断」。常态布局保持紧凑。下表描述状态与动作契约，展示位置遵循本段规则。

| 用户看到 | 进入条件 | 用户可以做什么 |
| --- | --- | --- |
| 已排队 | 消息及其附件已保存，等待当前轮释放发送或收尾 | 编辑、删除，或在 provider 允许时 Steer |
| 正在准备会话 | 读取和恢复历史、绑定或准备工作目录 | Stop |
| 等待 Git 检查点／正在创建 Git 检查点 | 等待相关锁／已取得锁并创建快照 | Stop，异常时复制诊断 |
| 正在启动／恢复 Claude 或 Codex | 在找可复用进程、启动进程或恢复 provider 会话 | Stop |
| 正在发送／已写入 Claude，等待回复／Codex 已接收，等待回复 | 写入开始／Claude 本地写入成功／Codex 返回关联的 turn ID | Stop。较久无响应时显示等待提示 |
| 正在回复 | 当前轮可归属的有效输出已到达 | Stop，按现有条件 Steer |
| 正在停止／正在确认原会话 | 已发出取消，或需要核对进程是否退出、原会话绑定和发送回执 | 继续编辑输入。再次点击 Stop 不创建新的取消请求 |
| 回复已完成，正在保存／正在保存 Git 检查点 | provider 成功结束，回复记录或 Git 尚未收尾 | 阅读回复、发送到队列；相关 Undo 等安全收尾 |
| 已停止／未送达／送达待确认 | 根据停止结果与保存的证据决定 | 发送新消息。明确未送达时可重试；待确认时可查看历史或复制 |

Enter 排队和手动 Steer 使用现有交互。短暂准备或收尾用短延时避免提示闪动，首次回复的长等待提示建议 60 秒，按阶段重置计时。长工具、审批、问答走已有交互。运行超时、CLI 退出、用户 Stop 和检查点降级有各自结果。达到安全终态前仍能输入，队列等待时显示原因。

## 运行时、持久化与日志

在 provider I/O、Git 和保存操作的真实边界发阶段事件。运行时保有一份按会话和轮次划分的进度快照，复用 `TurnLease` 的代际隔离以及 `Update` 的发布通道。UI 根据快照渲染，`turn_log` 从同一观测点记录。日志写入允许丢诊断采样，界面和恢复不读取日志。UI 仅在阶段、操作或提示可见性变化时更新，详细计时由诊断记录提供。旧租约的迟到 UI 事件、DB 和 Git 结果不能推进新轮，原 provider 会话的可靠晚到回执仍可按原消息归属写回。

独立维护三条状态，避免用一个 `busy` 或 `finished` 推断业务结果。

1. **消息**记录稳定消息 ID、发送尝试边界和可靠回执。复用队列、用户行身份和现有回执，为未覆盖的首次发送增补最小持久字段。记录「即将执行写入」后才调用外部传输。只有尚未跨过写入边界，或协议证明拒收时，才开放显式重试。部分写入、崩溃时无可靠结论及不明 Steer 进入待确认。恢复时仅接受能和原发送关联的回执或历史证据，重复正文不能用于匹配。晚到回执按消息 ID 和尝试归属去重，只修正原消息。队列中的待确认消息可以留待核对，用户明确发起的新消息可在原会话安全释放后继续，队列泵跳过待确认项。
2. **provider 轮次**记录准备、启动、运行、中断、成功或失败。首个协议帧可以是冷启动握手，只有当前轮的有效输出才能结束等回复阶段。Codex 已接收依赖和请求关联的 turn ID，Claude 的本地输入写入使用对应文案。在已经绑定的会话，重开 CLI 时使用原 `provider_id` 或 `threadId`；绑定未能恢复时保留消息并提示处理，禁止悄悄开新会话。未送达的旧消息和用户新发的消息分别处理。
3. **收尾**记录回复与检查点各自是待保存、成功、可恢复或失败。provider 成功返回就发布「回复已完成」；先把最终回复和必要的回执、归属写入现有数据库或待恢复日志，再做可能慢的 Git 收尾。收尾就绪前接收下一条到队列；回复可恢复且已可靠释放检查点保护后，可以降级放行下一条。先恢复最终记录，再为下一条分配行位置。Git 超时或旧结果被撤销时，持久记录对应基线的缺失原因，禁止用历史一轮的快照冒充当前 Undo。稍后已变化的工作区不能通过补拍冒充原回合快照。

| 场景 | 认定已送达所需的证据 |
| --- | --- |
| Claude 首发、后续轮次 | `stdin` 写完只显示「已写入」。沿用 Steer 的 UUID 回放机制，先在支持版本上验证普通消息能否用持久化的尝试 UUID 匹配回执或原会话历史，或以可确实归属于本轮的成功输出作为证据。CLI 下线后仍缺证据时显示待确认。 |
| Claude Steer | 与原发送 UUID 匹配的回放或等价 provider 回执。 |
| Codex 新轮 | 和本次 RPC 关联的已成功响应所返回的 turn ID，或在原 thread 下可和本次请求唯一关联的协议事件或历史项。 |
| Codex Steer | 和本次 Steer 请求关联的成功响应，或可唯一匹配的消息项。原 turn ID 可能同时对应多条 Steer，单独出现不足以确认。 |

Stop 在准备或 Git 中先取消该轮工作和拥有的 helper。运行中调用 provider 中断，仍未确认时按现有约 10 秒宽限启动本会话的强制停止。过了 provider 阶段进入保存的路径使用独立的收尾预算。保留 `TurnLease` 的失效检查和 Windows 进程所有权校验。停止请求应幂等。CLI 主进程已退出时只给有界输出收尾，防止子进程继承管道让 UI 永远等待。若已有可靠终帧则以终帧为准。Stop 与自然结束竞态时，对已完成且有证据的回复走恢复流程。仍可能写共享 checkout 的旧轮继续持有工作区保护，直到确认退出或有证据支持安全降级。业务层按 session 控制 Stop，文件层按重叠范围保护 Undo。

「回复已完成」先由 UI 消费。Operator 继续在结果已持久化且具备交付条件后，按现有完成身份生成通知。Git 收尾期间的早到阶段更新不触发完成报告。

Windows 日志继续使用 `native.log` 与现有轮转文件。每条只含内部会话与轮次 ID、provider、阶段、结果、耗时和允许记录的诊断字段。区分等待时间、Git 执行时间和收尾结果，锁持有侧只记录操作类型和时长，避免把无法观测到的持有者解释成已知原因。「复制诊断」默认拷贝当前轮的时间线和安全字段。UI 和日志失败互不阻塞。

关键入口是 [runtime Update](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-gpui/src/runtime.rs:86)、[TurnLease](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-gpui/src/runtime/turn_lease.rs:54)、[队列](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-gpui/src/conversation/follow_up.rs:358)、[历史恢复](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-gpui/src/conversation/history.rs:226)、[最终回复恢复](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-gpui/src/runtime/recovery.rs:429)和[阶段记录](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-core/src/turn_log.rs:51)。路径用于定位规划所依据的 `99f13526`，实施分支以届时的上游为准。

## Git 检查点互斥

目前 `Store` 的 `gate` 覆盖快照、收尾、评审查询及 Undo 等操作。30 秒启动预算覆盖加锁和 Git 子命令。已有按 Worktree 的私有 index、跨实例 capture 文件锁、重叠范围检查和 skipped baseline 标记。部分操作会扫描其他 session 的 review，或修改 peer 的归属记录。迁移必须保留这些跨会话保护。 [全局锁](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-core/src/checkpoint.rs:180) · [重叠扫描](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-core/src/checkpoint.rs:888) · [跨实例锁](C:/dev/monoptah/.worktrees/windows-codex-turn-diagnostics/crates/monocode-core/src/checkpoint.rs:1711)

- 第一段按能证明独立的 Git 仓库拆分。先梳理 Capture、Finalize、ReviewStatus、ReviewDiff、Undo、Keep、Forget 的读写集，统一接入协调器。规范化 Worktree 根目录和 Git common dir，处理 Windows 路径大小写、链接和嵌套范围。不能识别且可能碰共享状态时，进入对所有相关域有效的保守保护或安全失败。跨仓库的删除或移动分阶段处理，在已知域里按固定顺序获取保护。
- 第二段让同一仓库不同 Worktree 的私有索引和快照准备并行，仅在访问会冲突的共享 ref 或元数据时短暂串行。共享表、租约、路径重叠判定用短临界区，持有该锁期间不跑 Git 或等待 I/O。Undo 对重叠的物理文件范围独占，覆盖常规写入、跳过基线的写入和仍可写文件的子进程。两个会话只有在能跨应用实例原子登记为共享轮次时才允许同时写同一范围，期间禁用相关 Undo。现有文件锁保护私有 index，跨实例的写入和 Undo 预留还须有原子获取及可在重启后核对的所有者记录，核对时使用进程创建身份及退出证据。所有权无法确认时暂停或拒绝该操作，超时与租约失效本身不足以解除保护。
- 遇到启动预算耗尽，沿用「证明安全后可跳过检查点」的语义，持续记录所有权并显示本轮 Undo 不可用。正在 Undo、路径归属不明、跳过标记无法保存等情形保留输入并给出具体错误。首个 PR 保留 30 秒启动预算，隔离后用实际 P95 等锁与 Git 用时确定是否分别缩短。PR 2 在现有全局保护下区分回复结束与安全收尾，并可取消对应的 Git 工作。PR 3 接入新的保护后，收尾使用独立预算，暂定 30 秒后发起取消。经确认安全释放并持久记录失败状态，才可以降级放行下一条。慢同仓库仍可能出现受保护等待，独立仓库不共享长时锁。

## 兼容性与回滚

复用 SQLite 和已有恢复目录，新增记录向前兼容、迁移可重复；旧数据缺字段按历史实际证据解释。读到旧的无回执记录时不会自动补发。保留现有 Git ref、review 命名和只在确认过的文件上 Undo 的行为。确认新老 Windows 包均可读取旧会话 fixture；降级时未知在途消息保留为暂停或待确认，禁止由旧队列重新执行。若旧版读写模型无法表达该状态，先在预览的隔离数据副本验证兼容，正式开放前完成兼容迁移。每个阶段可单独回滚，已经安全落盘的回复及队列记录可以继续读，Git 迁移可退回受保护的串行路径。
