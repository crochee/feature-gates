# Changelog

本文件记录 `feature-gates` 的对外可见变更。格式参考
[Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本遵循
[SemVer](https://semver.org/lang/zh-CN/)。

## [Unreleased]

## [0.2.0] — 2027-01-01

破坏性重写：声明方式从 `feature_set!` 宏改为 `#[derive(FeatureSet)]`，公开面从 25 项收敛到 12 项，
Feature 上限从 64 提到 256。0.1.0 的 API 全部移除，迁移等于重写声明（通常只是换个语法）。

### Added

- `#[derive(FeatureSet)]`（由 `feature_gates::FeatureSet` 重导出，不要直接依赖
  `feature-gates-derive`）：声明一个无字段 enum，每个变体带 `#[stage(…)]`。derive 在 enum 上生成
  `ALL`、`name()`、`stage()`、`since()`、`enabled_by_default()`；不生成 `Debug` / `Clone` / `Copy`。
- `#[stage(Stage, default = <bool>, since = "<版本>")]`：阶段决定默认值与锁定——`Alpha` 默认关、
  `Beta` 默认开、`GA` 恒为开启且锁定（不能声明 `default`）、`Deprecated` 自动锁定且 `default`
  必须声明。`Alpha` / `Beta` 偏离阶段默认时才写 `default`；没有单独的 `lock` 开关。可选的
  `since` 记录进入当前阶段的服务版本，纯元数据。
- `FeatureGate<S>: FromStr + Default`：`"A=true".parse::<FeatureGate<S>>()` 从默认值出发解析一层；
  `FeatureGate::<S>::DEFAULT`。
- `FeatureGate::with_overrides(self, raw)`：按值叠加一层，失败时原 gate 不变；多来源（配置文件、
  环境变量、命令行）逐层应用。clap 的 `env = "…"` 与命令行参数都走 `FromStr`，不需要
  `value_parser`。
- `FeatureGate::is_enabled(S)`、`is_enabled_named(&str) -> Option<bool>`、`any_enabled(Mask<S>)`、
  `all_enabled(Mask<S>)`、`known_features() -> impl Iterator<Item = (S, bool)>`；`Mask<S>` 的
  `NONE` / `of(S)` / `|`。
- 位集宽度随 Feature 数自适应：≤ 64 个为 `u64`，更多为 `[u64; N]`；上限 256。
- `Stage`、`Error`（含各变体）标记为 `#[non_exhaustive]`。
- 违规由 derive 在出错的 token上报带 span 的诊断：缺少 `#[stage]`、`GA` 声明 `default`、
  `Deprecated` 缺 `default`、未知阶段或 key、超过 256 个变体、带字段的变体、泛型 enum。
- 公开 API 基线（`public-api.txt`）与 `cargo-semver-checks` 门禁进 CI。

### Removed

- `feature_set!` 宏，以及它生成的每个 Feature 的零大小类型、`Feature` / `FeatureOf<S>` trait、
  `<Set>Ext` 访问器 trait（`gate.lease_checkpoint()` 这类方法）、`Meta` / `FeatureInfo` 公开类型。
- `FeatureGateBuilder`（`new` / `try_parse` / `build`）；`FeatureGate::parse` 作为 clap
  `value_parser` 的用法。
- `FeatureGate::bits()` / `from_bits()`、`Mask::ALL`、`Mask::bits()`：改为隐藏项或移除。
- `is_enabled` / `any_enabled` / `all_enabled` 不再是 `const fn`；`const` 上下文只剩 `DEFAULT`。
- 对 `paste` 的依赖（RUSTSEC-2024-0436，已停止维护）。

### Changed

- 查询绑定到 enum 变体：`gate.is_enabled(Set::X)`；`known_features()` 产出 `(Set, bool)`。
- 违规从 `E0080` const panic 改为带 span 的 derive 诊断。
- 编译期依赖 syn / quote / proc-macro2，放在独立的 `feature-gates-derive` crate（发布顺序：
  先 derive，再本 crate，版本号同步）；运行时仍零依赖。
- 仓库改为 `crates/` 布局的 Cargo workspace。
- 基准（相对 0.1.0）：`is_enabled` 常量 0.48 ns、`any_enabled` 0.73 ns 持平；`try_parse` 64 对
  1.17 → 1.12 µs；`is_enabled_named` 4.9 → 3.9 ns；70 个 Feature 的查询与 64 个相同。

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

[Unreleased]: https://github.com/crochee/feature-gates/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/crochee/feature-gates/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/crochee/feature-gates/releases/tag/v0.1.0
