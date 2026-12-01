# Tree 收起后的 48px 状态栏

## Goal

原 Tree 布局 PRD 要求收起后保留 48px 状态栏、点击项目头像打开滑出树，但 origin/main 上 Ctrl+B 会整个隐藏 Tree 侧边栏。补上这个状态栏。

## Requirements

- TBD

## Acceptance Criteria

- [ ] TBD

## Notes

- Keep `prd.md` focused on requirements, constraints, and acceptance criteria.
- Lightweight tasks can remain PRD-only.
- For complex tasks, add `design.md` for technical design and `implement.md` for execution planning before `task.py start`.


## 结论（2026-12-01）

不做了。Dropped 2026-12-01 by user decision: the 48px collapsed bar was removed on purpose in a552ac16 (PR #22); collapsing hides the Tree sidebar.
