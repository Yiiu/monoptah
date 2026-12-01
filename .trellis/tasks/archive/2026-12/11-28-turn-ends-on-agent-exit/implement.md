# 实施计划

分支 `fix/turn-ends-on-agent-exit`，worktree `.worktrees/turn-ends-on-agent-exit`，基于 `origin/main` `1dba3240`。

1. [ ] 新建 `crates/monocode-core/src/provider/exit_drain.rs`：`EXIT_DRAIN`、`ExitDrain`、`exit_message`，以及单元测试和两个集成测试。
2. [ ] `provider.rs`：注册模块；循环里用 `ExitDrain` 替换 Windows 专用的 `last_exit_check`；合法帧调用 `frame`；`Disconnected` 与到期共用结束逻辑；停放前检查进程是否存活。
3. [ ] `provider/follow_up.rs`：更新 `"Provider exited"` 断言。

## 验证（全部改完后一次）

Windows（本机，`CARGO_TARGET_DIR` 指向主 checkout 的 `crates/monocode-gpui/target`）：

```bash
cargo fmt --manifest-path crates/monocode-gpui/Cargo.toml --all
cargo clippy --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-core --all-targets --profile native-dev -- -D warnings
cargo test --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-core --profile native-dev --lib -- provider::
```

Linux 和 macOS 由 PR 的 CI（`native.yml` 的 core 测试）覆盖。

## 交付

PR 标题：`fix(native): end the turn when the agent process exits`。回滚：revert 该 PR。
