# 本地会话发送、Stop 与 Git 检查点隔离

## 目标

用户在 Windows 同时运行多个 Claude Code 会话时，可以从 Chat 看出当前是在等 Git、启动或恢复 Claude、等消息送达、等回复，还是在保存改动。卡住后点击 Stop，应能在原会话继续发送，已送达的消息应只出现一次，其他会话可以继续工作。Codex 本地 Chat 提供相同的体验，状态文案以各自可观测的协议证据为准。

## 背景

- PR [#39](https://github.com/Yiiu/monoptah/pull/39) 修复了 Stop 一直等待和 Windows 缺少阶段日志。PR [#35](https://github.com/Yiiu/monoptah/pull/35) 增加已完成回复的持久恢复，保护后续消息和附件。PR [#37](https://github.com/Yiiu/monoptah/pull/37) 保障 Operator 完成报告的恢复与去重。它们已包含在 `c9e1f5f9`，也进入本机 `preview.1`。
- Windows 现场已观察到一次 Claude Stop 正常结束。原会话续发一次和邻居会话仍回复已有隔离测试覆盖，本机交互尚需跑完这条链路。另有一轮 Codex 在共享 Git 检查点锁前等约 30 秒，跳过基线后继续运行；当时锁的持有方未知。
- 本地 `99f13526`（`preview.2`）补齐 Codex 恢复、接收及首个回复的日志，还有 Git 锁超时的持有操作。它是规划参考，实施前须确认上游是否已包含这部分。

## 要求

| 编号 | 需求 |
| --- | --- |
| R1 | 在消息旁显示排队、发送中、未送达及可用操作。等待较久、收尾阻塞或需要处理时，在现有输入区显示一句真实原因。详细阶段和耗时随诊断提供。权限确认或用户问答使用现有交互。 |
| R2 | Stop 有明确的阶段和终态。停前可证明未送达的发送保留正文、附件和设置，支持显式重试。证据不明的发送保留「送达待确认」，可用晚到回执收敛，禁止自动重发。接下来新发的消息沿用已绑定的原代理会话。 |
| R3 | 回复结束后立即可读。Git 或记录仍待收尾时，明确显示原因，使下一条可以排队。回复在保存故障和重启后仍可恢复。Undo 只在基线、归属以及相关写入状态安全时可用。 |
| R4 | 独立仓库的 Git 检查点互不等待。对同仓库的独立 Worktree，工作区级操作可以并行，共用数据上的冲突操作在相应范围内串行。同 checkout 或有重叠文件范围的任务保留 Undo 写入保护。 |
| R5 | UI 和 Windows 日志使用同一套阶段语义。可按会话和轮次串联等待的锁、Git 操作、代理启动、消息证据、首个回复、Stop 结果和收尾。日志不写入提示正文、附件、命令参数或凭证。 |
| R6 | 应用重启、进程退出、旧版本会话、排队和 Steer 使用一致的恢复规则。Operator 已有完成报告协议继续通过，并保留 provider 专属的会话身份。 |

## 验收

- [ ] **R1、R5** 注入「等锁」「Git 正在跑」「启动未完成」「已写入但无回复」「回复已结束仍在收尾」五种阻塞。超过相应等待阈值时，UI 短提示与 `turn_log` 能指向同一原因，复制诊断后能看到阶段耗时。提示随阻塞解除消失，短暂正常阶段不闪出提示，初始化握手不计作当前消息的响应。
  部分完成，余项移至 `12-04-turn-lifecycle-followups`。#40 的 `waits_use_actual_boundaries_and_stop_ignores_late_output`、`a_codex_handshake_does_not_end_a_wait_for_real_output`、`checkpoint_timeout_identifies_the_operation_holding_the_gate` 覆盖等锁、等回复和握手；五种阻塞逐一注入并比对 UI 与 `turn_log` 的整体验证没有记录。
- [ ] **R2、R6** Windows 安装包中同时运行两个 Claude Chat。在 A 故意卡住后点击 Stop，A 的下一条在原 Claude 会话 ID 下可见且只出现一次，B 继续运行并回复。保留两边 provider 历史和同轮脱敏日志作为证据。Codex 另验 `threadId`、中断无响应和续发。
  Claude 部分完成：Windows 预览安装包中 A 点击 Stop 约 1.3 秒结束，续发回到同一 Claude 会话 ID 且只有一条提交，B 正常回复（见 `implement.md`「Windows 验证记录」）。Codex 首个回复前 Stop 约 1 秒结束，原线程续发一次后回复。Codex「中断无响应」没有实测记录，移至 `12-04-turn-lifecycle-followups`。
- [x] **R2、R6** Stop 或重启发生在写入前、写入边界不明、已收到可靠回执三种时点。三种结果分别为可显式重试、保留待确认、认定已送达。重复点击、重复回执和迟到回执均不产生第二次写入；正文、附件、模型与权限设置仍可恢复。
  #40：`tracked_initial_prompt_stops_before_the_wire_if_the_boundary_isnt_saved`、`projection_keeps_desktop_queue_order_and_does_not_replay_uncertain_attempts`、`forced_stop_recovers_a_direct_send_by_attempt_id_without_replaying_it`、`exact_generation_claim_and_receipt_survive_other_openers_and_restart`、`a_recovered_unsent_message_requires_its_own_retry`。
- [x] **R3、R6** 注入慢 Git 收尾、SQLite 最终落盘失败、进程退出和旧 worker 迟到。回复按原顺序可见，重启可恢复，下一条只能在恢复或已安全降级后启动；旧 worker 的事件和写入不能改变新轮。Operator 向忙碌的父会话交付仍可恢复且只交一次。
  #40：`an_initial_receipt_write_failure_keeps_the_completed_reply`、`stop_and_terminal_observations_win_even_if_their_callbacks_arrive_late`、`releasing_a_finished_workers_owner_keeps_its_baseline_and_leaves_newer_turns_alone`；进程退出见 #42；Operator 见 #37 的 `operator_completion_waits_for_busy_origin_and_survives_duplicate_events_and_reload`。已知缺口：Stop 与成功终帧同批到达时输出可能被舍弃，移至后续任务。
- [x] **R4** 用同步屏障让仓库 A 的 Git 操作持续卡住，B 在解除 A 的阻塞前就可以完成检查点并发送。同仓库的两个 Worktree 也用屏障验证私有操作并行；同 checkout、嵌套范围和同一物理路径的 Windows 别名仍受同一套冲突保护。两实例不破坏私有 index、基线或 review 数据。
  #40：`different_repositories_finish_capture_before_the_first_gate_releases`、`linked_worktrees_finish_private_capture_before_the_first_gate_releases`、`same_session_overlapping_root_and_global_operations_conflict`、`a_live_undo_reservation_is_visible_in_another_process`，嵌套范围见 `nested_turns_share_work_but_sibling_path_prefixes_do_not`。同一物理路径的 Windows 别名没有专门测试，移至后续任务。
- [x] **R3、R4** Git 失败的轮次保留回复和清晰的检查点结果。没有安全基线时禁用对应 Undo。同 checkout 正有活跃写入、写入尚未确认退出或 Undo 正在恢复文件时，另一条轮次不能绕过互斥保护。
  #40：`final_checkpoint_timeout_survives_reopen_and_cannot_be_reused_for_undo`、`recorded_sparse_baseline_error_allows_a_protected_writer`、`another_store_reserving_undo_blocks_overlapping_capture_and_skip`、`captured_writer_protects_its_review_until_the_provider_releases_it`。

## 范围

第一批覆盖桌面本地 Claude 和 Codex 的结构化 Chat，以 Windows 安装包验收为主，保留 macOS 和 Linux 的现有行为。现有队列、历史、回执、Git 检查点和 Operator 完成报告是兼容边界。

独立后续范围是 TUI、SSH/Host/云端、其他 provider 的协议接入，及 Worktree 创建、PR 编排的产品改版。当前需求可沿用本地运行时完成。

## 收尾（2026-12-04）

由 [PR #40](https://github.com/Yiiu/monoptah/pull/40) 交付，合入 `1dba3240`；Linux 与 Windows 的 `native.yml` 全部通过。未勾选的部分和下列事项移至 `12-04-turn-lifecycle-followups`，本任务归档：

- macOS 验证、回滚到旧版本、Mono 视觉对比尚未执行。
- Claude 仅在 provider 历史中可见的 Steer 无法关联原轮时保持待确认。
- 较广 Native 测试中 8 项 Windows fixture 失败，旧构建同样复现。
