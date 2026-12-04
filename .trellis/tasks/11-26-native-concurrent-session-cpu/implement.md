# 实施与复测

## 收尾拆分（2026-12-05）

- `perf/native-editor-animation`：在 `a2f3f005` 上独立复验并交付编辑器 Git 和动画节拍，记录实际通过的场景。不要带入旧草稿的历史回放探针和工具链改动。
- `perf/native-concurrent-session-cpu`：保留原工作树的多会话及长历史回放草稿。先分离测量，再依复现结果选择待优化路径。#23 的长会话切换和 #24 的流式行复用已经合并，作为回归基线，不重新实现。关闭标签的内存与 GPU 回落按原验收标准独立跟进。
- Tree 总览已在 #41 归档。Windows 的代理退出已随 #42 交付，回复开始后的长静默提示已经归入 `12-04-overhaul-fold`，不在本性能任务补做。

## 原实施顺序

1. **准备基线。** 从包含 #23 和 #24 的 `origin/main` 建独立验证环境，记录双方的源码提交、构建配置、fixture 参数和采样区间。对照[继承记录](research/resource-usage-handoff.md)，只提取已核对的 Git 与动画候选文件和对应变更。用两次原版发布构建回放建立自然波动基线。
2. **复验并交付已有候选。** Git 和动画分别与原版对照，跑完各自的单元测试和[场景矩阵](design.md#回放)。编辑器 Git 用仓库级 diff 和 Git 启动计数验证，动画用固定时钟及帧归因验证。两项再合入同一个验证构建。
3. **建立多会话回放。** 用同一个验证构建完成单流、前台加隐藏流、生成中切回三组测量。回放确认每条流的并发区间、切换时的源行序号、首个内容帧，以及两条会话各自的落盘摘要。先收集投影、布局和保存计数，再决定动哪个路径。
4. **修复已定位的路径。** 用完整重建核对行序和锚点，用落盘、审批及停止回归核对事件语义。复跑 #24 的普通工具和固定子代理用例。稳定文本段的重复工具解析保持为零，重建从当前回复的起始行开始。若额外开销落在基线波动内，记录结果以及现场样本与回放的条件差异。
5. **验证资源生命周期。** 同一发布构建重复打开和关闭视图、停止运行中会话、归档空闲会话。比较每轮回落后的物理内存、图形缓存及代理子树。沿可复现的保留路径定位并回归正常预热、续聊和退出。
6. **跑最终对照。** 同机至少各跑一轮正序和反序的发布构建对照，再跑编辑器与多会话组合场景。逐项核对 CPU 收益是否超过原版波动、是否有对应计数支撑，以及可见时延、滚动帧耗时、切回首帧和最终内容。保存复跑参数与分阶段结果。

```sh
cargo fmt --manifest-path crates/monocode-gpui/Cargo.toml --all -- --check
cargo clippy --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-core -p monocode-gpui --all-targets --profile native-dev -- -D warnings
cargo test --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-core --profile native-dev scm::
cargo test --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-gpui --profile native-dev file_editor -- --test-threads=1
cargo test --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-gpui --profile native-dev pulse:: -- --test-threads=1
cargo test --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-gpui --profile native-dev review:: -- --test-threads=1
cargo test --locked --manifest-path crates/monocode-gpui/Cargo.toml -p monocode-gpui --profile native-dev transcript:: -- --test-threads=1
```

按改动路径补跑 `conversation::`、`runtime::persistence::`、图形缓存及代理生命周期回归。复用 [Native 工作区检查命令](../../spec/native/index.md#quality-check) 和 [实时回放说明](../../../scripts/perf/README.md)。发布构建和复跑参数写入[验证记录](research/verification.md)。

## 下一轮长会话 CPU

1. **先拆回放。** 冻结现有候选源码及这轮共有探针作为新的长会话基线，复用历史遍历入口导出[分阶段基线](design.md#分阶段基线)里的时间戳与计数。将原有同时切换和滚动的全量遍历作为功能回归。固定代表样本和默认三轮同构建基线，确认脚本命中首次打开、回收后重开、热切换、稳定滚动及更早历史五种状态。每轮使用同一批切换事件与滚动区间，按轮计算分位数。
2. **用计数挑第一个改动。** 先看冷切换。确认读、解码、解析或投影中的重复工作后，仅更改对应边界。若滚动开销更大且更稳定，则先做行高或文本布局复用。各候选独立开启验证并保留原基线，便于定位退化。
3. **补实际行为回归。** 历史路径覆盖 `conversation::history`、`transcript::history`、`shell::session_loading` 以及涉及的 Core 存储测试。滚动覆盖 `transcript::measurements`、往返滚动的实际行高、分页接缝和字号／宽度变化。流式索引路径补跑 `streaming_text_reuses_ordinary_tools` 和 `streaming_text_reuses_the_pinned_agent`，用完整重建验证映射与滚动位置。
4. **逐项验收与复跑。** 默认三组配对，轮换前后顺序，收益接近基线波动时补跑。验收同时要求实际 CPU 工作减少、对应操作计数减少，以及交互和资源检查通过。记录可复跑参数和失配组。最后用同份真实会话快照重跑全量覆盖，并对资源关闭回落和原有多会话路径复验。
