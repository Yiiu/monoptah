# 本地会话生命周期遗留项

父任务：`11-28-windows-stuck-turns`。承接 `11-30-native-turn-lifecycle`（PR #40）合入后未覆盖的验证和已知缺口。各项相互独立，可以分别提 PR。

## 遗留项

| 编号 | 事项 | 来源 |
| --- | --- | --- |
| F1 | Stop 标记与成功终帧在同一批次到达时，取消过滤可能把这批输出整体舍弃。 | PR #40「Remaining validation」 |
| F2 | Claude Steer 只在 provider 历史中可见、无法关联原轮 transcript 时，一直保持「送达待确认」。 | PR #40「Remaining validation」 |
| F3 | Claude 新会话在 CLI 报出会话 ID 之前就对外公布（`provider.rs` 中 `claude_new_session` 分支先推送 `Event::SessionId`）。启动器在报出 ID 前退出时，会话会绑定到一个不存在的 Claude 会话。未提交的修复见 `provider-session-id.patch`（另存为 stash「provider.rs: publish Claude session id only after stream reports it」），基于 `e3998324`，需要在当前 main 上重做。 | 主 checkout 遗留的未提交改动 |
| F4 | 验证 Codex「中断无响应」：Codex 不确认 interrupt 时，Stop 仍按期限结束并能在原 `threadId` 续发。 | `11-30-native-turn-lifecycle` 验收 R2/R6 |
| F5 | 逐一注入「等锁」「Git 正在跑」「启动未完成」「已写入但无回复」「回复已结束仍在收尾」五种阻塞，确认 UI 短提示与 `turn_log` 指向同一原因，阻塞解除后提示消失。 | 验收 R1/R5 |
| F6 | 同一物理路径的 Windows 别名（大小写、短文件名、junction）在检查点冲突保护中被视为同一路径。 | 验收 R4 |
| F7 | macOS 验证（`npm run native:check:mac`）、回滚到旧版本时在途发送和待确认记录的兼容性、Mono 视觉对比。 | PR #40「Remaining validation」 |
| F8 | 较广 Native 测试中 8 项 Windows fixture 失败（Terminal 列表、Worktree、Today 附件），旧构建同样复现。 | `11-30-native-turn-lifecycle/implement.md` |

## 约束

- F3 不能破坏 PR #40 的 R2：Stop 发生在消息写入 CLI 之后、Claude 报出 ID 之前时，下一条消息仍要接回原会话。修复前先确认这条路径是否依赖提前公布的 ID。

## 验收

- [ ] F1：自动测试让 Stop 与成功终帧同批到达，回复完整可见且只保存一次。
- [ ] F2：Steer 只出现在 provider 历史时，有明确的收敛规则（确认或显式重试），并有测试。
- [ ] F3：启动器在报出 ID 前退出不留下会话绑定；写入后、报出 ID 前 Stop 的续发仍回到原会话。两条都有测试。
- [ ] F4：Windows 实测或 fixture 记录 Codex 不确认 interrupt 时 Stop 的耗时和续发的 `threadId`。
- [ ] F5：五种阻塞的注入记录（UI 文案、`turn_log` 阶段、耗时）。
- [ ] F6：别名路径冲突的 core 测试，Windows 上通过。
- [ ] F7：三项检查的记录。
- [ ] F8：逐项判定修复或标为与 Windows 环境相关并说明原因。
