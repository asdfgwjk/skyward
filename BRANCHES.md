# 分支与远端

## 主线

- **`main`** —— 本线（Ace 6，`*-ossi`），当前 `theme-home 0.6.2` 所在
- `origin` = `https://github.com/liuyimeng1024-ui/skyward-for-oneplusace6.git`，`main` 跟踪 `origin/main`
- **只有 `main` 推送到 GitHub**；本地 pre-push 钩子拒绝推其他分支（标签允许）

## 本地支线（不推送到 GitHub）

- `port-0.5.2` —— 0.5.2 移植线
- `theme-home-madrid` —— madrid 主题/home 线
- `anim-dev`、`anim-frost`、`anim-light`、`anim-merged` —— 动画实验
- `upstream-main` —— 上游 v0.5.2 基线

这些分支已取消 upstream，`pushRemote` 设为不存在的 `no-push`，推送会被拒绝。

## 远端

- `origin` —— 我们的 GitHub 仓库（只接收 `main` 与标签）
- `upstream` = `https://github.com/kirklin/skyward.git` —— 上游，只读拉取

推送：`git push origin main`（需要 GitHub 凭据）。
