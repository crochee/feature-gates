# Changelog

本文件记录 `feature-gates` 的对外可见变更。格式参考
[Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本遵循
[SemVer](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### Changed

- 声明方式改为 `#[derive(FeatureSet)]` 到无字段 enum 上，每个变体带 `#[stage(Alpha | Beta | GA |
  Deprecated)]`。`feature_set!` 宏、每个 Feature 的 ZST、`Feature` / `FeatureOf`、`<Set>Ext`
  访问器、`Meta` / `FeatureInfo` 全部移除。查询用 `gate.is_enabled(Set::X)`，`known_features()`
  产出 `(Set, bool)`；元数据是 enum 上的方法：`ALL`、`name`、`stage`、`since`、`enabled_by_default`。
- 位集宽度随 Feature 数自适应：≤ 64 个为 `u64`，更多为 `[u64; N]`；上限从 64 提到 256（名字索引
  每 Feature 4 个 `u16` 槽，表大小随 set 自适应）。70 个 Feature 的 `is_enabled` 与 64 个同为 0.48 ns。
- 解析入口：`FeatureGate<S>: FromStr`（从默认值出发解析一层）与 `with_overrides(self, raw)`
  （按值叠加一层，失败时原 gate 不变）。`FeatureGateBuilder` 移除；clap 不再需要 `value_parser`。
- 公开面收敛：`bits` / `from_bits` / `Mask::bits` 改为隐藏项，`Mask::ALL` 移除；`const` 上下文只剩
  `FeatureGate::DEFAULT`（查询经过内部的 `Bits` trait，stable 上 const fn 不能调 trait 方法）。
- 阶段决定默认值与锁定：`#[stage(Stage)]` 就够了——`Alpha` 默认关、`Beta` 默认开、`GA` 恒为开启
  且锁定（不能声明 `default`）；`Deprecated` 自动锁定，`default` 必须声明。与 etcd / Kubernetes 一致。
  `Alpha` / `Beta` 需要偏离默认时再写 `default = …`；没有单独的 `lock` 开关。
- 可选的 `since = "1.2.0"`（`#[stage(Beta, since = "1.2.0")]`）：记录 Feature 进入当前阶段的服务版本，
  由 `Feature::since()` 读出。纯元数据，不影响解析与查询。
- 违规由 derive 在出错的 token 上以带 span 的诊断报出（缺少 `#[stage]`、`GA` 声明 `default`、
  `Deprecated` 缺 `default`、未知阶段或 key、超过 256 个变体、带字段的变体、泛型 enum），不再是
  `E0080` const panic。
- `Stage`、`Error`（含各变体）标记为 `#[non_exhaustive]`：下游 `match` 需要通配分支，以后加变体
  或字段都不是破坏性变更。
- 依赖：去掉 `paste`（RUSTSEC-2024-0436 例外随之删除），编译期依赖 syn / quote / proc-macro2，
  放在独立的 `feature-gates-derive` crate；运行时仍零依赖。发布时先发 derive，再发本 crate。
- 仓库改为 `crates/` 布局的 Cargo workspace。

## [0.1.0] — 2027-01-01

首个版本。

### Added

- `feature_set!` 宏：声明 0–64 个 Feature，生成每个 Feature 的零大小类型、`Feature` /
  `FeatureOf<Set>` 实现、set 类型 + `FeatureSet` 实现，以及 `FeatureGate<Set>` 上的
  snake_case 访问器扩展 trait `<Set>Ext`。每个 Feature 的常量全部按名派生自 set 的 `META`
  表格（单一事实来源）。编译期校验：数量 ≤ 64、访问器不重名、不与 `FeatureGate` 固有方法名
  冲突——每条都有 `compile_fail` doctest。
- `FeatureGateBuilder`：`try_parse`（唯一解析原语，可层层叠加）与 `build`；成功路径零堆分配，
  失败时 bits 原子不变，同名 last-write-wins，空输入为 no-op。
- `FeatureGate<S>`：`#[repr(transparent)]` 的 `u64`，`Copy` + 无条件 `Send`/`Sync`；
  `is_enabled::<F>()`（`const fn`）、`is_enabled_named`、`any_enabled` / `all_enabled`
  （收 `Mask<S>`）、`known_features`、`from_bits`、`bits`、`DEFAULT`、`parse`。
  不变量：锁定位在构造时归一化为默认值，所有查询都是一次位测试。
- `Mask<S>`：只能由本 set 的 Feature 组成的位掩码（`of` / `NONE` / `ALL` / `|`），
  跨 set 查询是编译错误。
- `Feature` / `FeatureSet` 为密封 trait；`FeatureSet` 只需提供 `META`，其余位掩码与
  编译期名字哈希索引全部派生。
- `lock = true`：锁定 Feature 为默认值，覆盖即 `Error::LockedFeature`。
- `Error`：`UnknownFeature`（附已知项）、`InvalidFormat`、`LockedFeature`，
  实现 `Display` + `std::error::Error`。
- clap 集成无需 feature：`FeatureGate::<S>::parse` 直接作为 `value_parser`，
  库本身不依赖 clap；`examples/with_clap.rs` 演示两种用法。
- `benches/gate.rs`（criterion）与 `tests/zero_alloc.rs`（成功路径零堆分配门禁）。

[Unreleased]: https://github.com/crochee/feature-gates/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/crochee/feature-gates/releases/tag/v0.1.0
