# 设计：agent 进程退出后结束回合

基于 `origin/main` `1dba3240`（#39 Stop 恢复与 #40 回合生命周期已合并）。

## 现状

- `provider.rs::run_operation` 的循环只在 stdout EOF（`RecvTimeoutError::Disconnected`）或协议报告 done 时结束。
- Windows 上 Timeout 分支每秒 `wire.child.try_wait()` 一次，但只调用 `parked::record_end` 写日志，回合不结束（#28 留下的缺口）。
- 回合结束后 `parkable` 的 wire 会被 `parked::put` 留着复用，不检查进程是否已退出。

## 方案

新模块 `provider/exit_drain.rs`：

```rust
pub(super) const EXIT_DRAIN: Duration = Duration::from_secs(2);
const EXIT_POLL: Duration = Duration::from_millis(250);
pub(super) struct ExitDrain { exited: Option<(Instant, Option<i32>)>, last_frame: Instant, last_poll: Instant }
```

- `poll(&mut self, child, now) -> Option<ExitStatus>`：每 `EXIT_POLL` 调一次 `try_wait`，第一次发现退出时记下时间与退出码并返回状态（调用方在 Windows 上照旧 `record_end`）。所有平台都轮询。
- `frame(&mut self, now)`：收到一帧**合法 JSON**时调用。非 JSON 行（例如开发服务器往继承的 stdout 打日志）不重置计时，否则会永远等下去。
- `expired(&self, now) -> Option<Option<i32>>`：已退出，且距 `max(退出时刻, 最后一帧)` 已满 `EXIT_DRAIN` 时返回退出码。

`run_operation` 每轮循环在 `recv_timeout` 之前 `poll`；只有 `recv_timeout` 返回 Timeout（队列里没有排队的帧）时才检查 `expired`，这样消费方（`emit`）卡住期间排队的帧，包括 `result`，会先被处理（CodeRabbit 在 #42 指出）。被忽略的非 JSON 行到达时若已到期，先用 `next_frame` 向后看最多 256 行已排队的输出：找到协议帧就放回去照常处理，否则结束回合，所以不停打日志的进程也拖不住回合（CodeRabbit 第二轮指出）。取舍是“一定能结束”优先于“不丢帧”：排在 256 行以上被忽略的输出之后、或者还在系统管道里没进队列的帧会被丢掉，回合以退出错误结束。前提是 agent 已退出且该帧前面有超过 256 行被忽略的输出：要么有进程一直打日志、直到 2 秒后才又来一帧；要么消费方（`emit`）卡过了截止时间，而这些行和该帧在那之前就已排队，这时打日志的进程不必还在写（CodeRabbit 第三、四轮指出）。到期后与 `Disconnected` 走同一个结束函数 `end_after_exit(code)`：

1. `interrupted` → `Err("Stopped")`（与现在相同）。
2. Claude 且 `claude_turn_activity == Completed` → 正常结束（与现在相同）。
3. 否则 `Err(exit_message(kind, code, tail))`：`"{label} exited before finishing the reply (exit code N)."`，无退出码时省略括号；后面空一行附上 stderr 尾部最后约 2000 字节（lossy、去首尾空白）。`Disconnected` 也改用这句，旧文案 “Provider exited before completing the turn.” 不再出现。

停放：循环结束后用一次 `try_wait` 判断进程是否还活着；已退出的 wire 不进 `parked::put`，也不走 `settle_cancelled`，直接 drop（`Drop` 负责收尾）。

## 启动器

`reclaude.exe` 会等待 `claude.exe`（已在本机验证），Windows 的 `.cmd` 包装同理，所以通常直接子进程退出时 agent 也已退出。一个“提前退出、让真正的 agent 继续写”的启动器：每来一帧就重置计时，只有退出 **且** 2 秒无帧才结束。

已知代价：这种启动器下，如果 agent 在某个工具上安静地跑超过 2 秒，回合会被提前判定结束。目前没有已知启动器这样做，接受这个代价；以后若出现，改为看作业对象里是否还有该 agent 的进程。

## 测试（`provider/exit_drain.rs`）

- 单元：`ExitDrain` 状态机（未退出不到期；退出后到期；退出后的帧重置计时；以较晚的时刻为准）。
- 集成（Unix 与 Windows，沿用 `turn_log_tests.rs` 的 Python fixture + `.cmd` 包装）：
  1. Claude fixture 输出一段文字后启动一个继承 stdout 的孙进程（sleep 20 秒，pid 写入文件供测试结束时清理），向 stderr 写 `boom` 后以退出码 3 退出：回合在收到文字后 `EXIT_DRAIN + 1s` 内以 `"Claude Code exited before finishing the reply (exit code 3)."` 结束，错误含 `boom`，文字已送达。
  2. 启动器 fixture 收到 prompt 后启动 agent 子进程（继承 stdout，每 0.4 秒写一帧，共 6 帧，然后 `result`），自己立即退出：回合正常结束，6 帧全部送达。
- 更新 `follow_up.rs` 中断言 `"Provider exited"` 的测试。

## 回滚

单个 PR，可单独 revert；无持久化格式变化。
