# plugins/ 目录

本目录存放**插件清单**（E4 / G）。当前为骨架阶段：

- 内置平台声明在仓库根 `platforms/<id>/manifest.json`；
- 本目录留给社区 / 实验级插件，每份插件一个子目录 + `manifest.json`；
- 外部插件位于 `~/.buddy-switch/plugins/<id>/manifest.json`，**默认不加载**，需用户显式启用。

## 清单形状

见 `docs/specs/PLATFORM-PLUGIN-MANIFEST.md` §3 / §5 与 `docs/guides/plugins.md`。

## 当前条目

| 目录 | 分级 | 状态 | 说明 |
|:--|:--|:--|:--|
| `minimax-code` | experimental | 默认隐藏、不加载；适配器最小形态（四能力均不可用并注明原因），见 `crates/buddy-switch-core/src/modules/plugins/minimax_code.rs` |
