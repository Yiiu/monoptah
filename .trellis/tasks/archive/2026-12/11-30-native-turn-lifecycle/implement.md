# 实施与验证计划

## 起点

- 同步上游 Native 的最新合并记录。在专用 Worktree 上从上游起步，保护目前工作目录的未提交更改。
- 核对上游 PR #39、#35、#37 和 `99f13526` 的差异。Codex 日志已进入上游时沿用，未进入时复用最小诊断补丁。标注当前安装包所含提交，保留可对照的 Windows 日志样本。
- 先跑复现夹具，记录 Stop 请求到恢复可发的用时、是否用原 provider ID、输入写入次数、Git 等待和执行耗时，为后续变更留对照。

## PR 1 — 会话阶段和 Windows 诊断

1. 把既有日志观测点接入类型化的运行时进度，补足 provider 结束、Git 等待与执行、保存结束或失败。先覆盖本地 Claude 和 Codex。UI 与日志共享观测点，诊断文件保持可独立轮转。
2. 把排队与发送状态放在该消息上。长等待或失败时，在现有输入区显示一条原因提示及诊断复制入口，详细耗时进入诊断。状态能随面板切换保留，旧会话照常加载。使用本轮实时证据和现有按钮行为。新的操作可用性、重启后的发送状态和最终回复完整保存由 PR 2 交付。
3. 验证每个长等待能用 UI 短提示和同一轮日志定位，正常路径不会闪烁或挤动输入框。抢占、迟到事件和日志 I/O 压力不能改变已结束的会话或阻塞发送。

**发布点**。先交付 Windows 预览。该 PR 可以用来定位卡顿，Git 互斥和现有发送恢复策略此时仍沿用原实现。

## PR 2 — Stop、发送证据和收尾

1. 统一首发、队列和 Steer 的消息 ID、尝试记录、写入边界与回执。沿用历史加载和最终回复恢复日志，加入可重复的兼容迁移。
2. 把 provider 完成和收尾分别发布。确保最终回复已持久化或进入可恢复日志，再允许可能慢的 Git 收尾。后续消息可先排队。沿用现有 Git 全局保护取消收尾任务，确认写入一方安全释放后再恢复队列。PR 2 可独立于锁拆分交付。验证 Stop 在启动、写入、运行和收尾期间都只影响正确的会话。
3. 自动测试先覆盖取消、进程退出但管道未关、重复回执和部分写入。随后在 Windows 跑双 Claude 实测和 Codex 对照，在 B 已经开始正常回复时 Stop A。使用临时项目与单独测试会话，记录原 ID、消息次数、邻居会话结果及 Stop 延迟。旧 worker 的回执只能结算原消息，Git 成果只能属于仍有该操作权限的轮次。
4. 验证 PR #35 的附件和未保存回复恢复，以及 PR #37 父会话忙碌、重启和重复回执时的 Operator 报告。旧版本数据库 fixture 必须能升级；回滚前验证在途发送暂停兼容性。

**发布点**。只有 Windows 真实会话的「原会话、只发一次、邻居继续」及故障注入同时通过，才认定本需求的 Stop 端到端通过。

## PR 3 — 缩小 Git 互斥范围

1. 列出检查点所有调用方和数据读写范围，包含评审刷新、删除会话、嵌套仓库和另一应用实例。先验证独立仓库互不竞争，再让同仓库独立 Worktree 的私有工作并行。
2. 对 Worktree、Git common dir 和重叠的 path 保留正确的所有权。保留跨实例文件锁、跳过基线标记、脏文件及 shared turn 的 Undo 保护。用双实例屏障分别验证 Undo 先占用和发送先占用，覆盖嵌套范围、Windows 别名及进程退出和重启。对拿锁后触发取消、跨域扫描、路径识别失败和失败中途退出做故障注入。
3. 比较独立仓库、同仓库不同 Worktree、同 checkout 三组等锁及 Git 执行时长。在自动化隔离测试中，确切证明 B 发送发生在释放 A 屏障之前。接入收尾超时和可验证的降级，在新的并行保护下重复验证 PR 2 的队列恢复。

**发布点**。独立仓库并行与同 checkout Undo 回归达标后再开启新策略。同仓库的 Worktree 并行可独立提交和回滚。

## 验证顺序

在 `crates/monocode-gpui` 使用仓库定义的 profile。测试过滤名称在实施时可随文件结构调整，目前的入口包括下列命令。

```powershell
cargo fmt --all --check
cargo nclippy -p monocode-core -p monocode-gpui --all-targets -- -D warnings
cargo ntest -p monocode-core checkpoint::tests
cargo ntest -p monocode-core provider::turn_log_tests
cargo ntest -p monocode-gpui stop_transport_test -- --test-threads=1
cargo ntest -p monocode-gpui follow_up -- --test-threads=1
cargo ntest -p monocode-gpui operator_completions -- --test-threads=1
```

按实际修改补跑受影响的 recovery、submission 与 conversation 测试。合并批次从仓库根运行 `npm run native:check`，检查 Windows、Linux CI，并为 macOS 原生路径运行仓库定义的 Native 检查。Windows 交付带目标提交的 x64 安装包和脱敏记录。先记录失败复现，再对同脚本、同 fixture 比较结果。Live 会话、CLI fixture 和 Git 并发 fixture 的证据分别记录。

## 回滚与放行

- UI 阶段显示可以先发布或独立撤回。保持兼容日志字段，日志失败不能改变运行状态。
- 发送持久化变更采用可重复、向前兼容的迁移。确认留存草稿、队列、待确认发送和回复以后，再切换到旧版。若无法证明旧版兼容，保留已验证的预览环境，先处理待确认和旧版迁移。
- Git 并行变更在并发 fixture、安全 Undo 与 Windows 安装包通过后启用。需要撤回时使用原有受保护的串行路径，避免同时开启保护范围不同的两条路径。

## 开发基线

- 基于 `origin/main` 的 `c9e1f5f9`，包含 PR #39、#35、#37。`99f13526` 未进入该上游历史，用于对照 Codex 诊断与 Git 等锁的观测点。
- 在 Windows 上编译上游核心测试。将测试进程的 PATH 限于 Python 安装目录、Windows 系统目录和 Git CLI 目录后，Claude 发送阶段和失败写入测试、reclaude 停止隔离测试共 3 项通过。上游 Codex 中断测试另有 4 项通过。

## 实现记录

- 本地 Claude、Codex 的 UI 状态和诊断共用同一组阶段及轮次标识。发送记录放在 Native SQLite sidecar，写入前持久化并保护该次尝试的目标会话。收到可靠回执才确认送达。待确认记录重启后继续保留，Claude 可通过对应会话历史中的用户消息 UUID 补齐首发回执。
- 最终回复先写入会话记录或待恢复日志，再进入 Git 收尾。收尾有独立的 30 秒预算。超时需要持久化本轮不可 Undo 的标记，安全释放后允许下一条进入。检查点写入范围跟随旧 provider 的实际存活时间。
- 保留独立仓库、同仓库不同 Worktree、同 checkout 和跨实例测试。Windows 验证使用独立数据目录与临时 Git 仓库。

## Windows 验证记录

- 合并构建打包为 x64 NSIS 本地预览。从包中提取程序，校验与构建 SHA-256 一致后，使用 `--dev-data` 验收。
- Claude A 和 B 使用两个真实会话并行运行。A 点击 Stop 后约 1.3 秒结束，续发回到同一个 Claude 会话 ID，只有一条提交记录。B 完成工具运行并正常回复。测试进程仅使用临时仓库中的等待命令。
- Codex 在首个回复前 Stop，约 1 秒结束。原线程接收一次续发，约两分钟后返回回复。等待期间输入区显示等待首个 Codex 回复和复制诊断按钮，收到回复后提示消失。
- Core 定向测试 96 项通过，2 项为由其他测试启动的专用 fixture。Native 生命周期定向测试 59 项通过。两项任务合并之后的 Native 测试 43 项通过。
- 较广的 Native 测试有 8 项 Windows fixture 失败，在旧构建也复现。涉及 Terminal 列表、Worktree 和 Today 附件。Linux、macOS 和旧版回滚验收尚未执行。
- Claude 仅历史可见、无法关联原轮 transcript 的 Steer 继续保留待确认。Stop 标记与成功终帧并发到达时，当前取消过滤仍可能舍弃同批输出。
