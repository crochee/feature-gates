# Changelog

本文件记录 `feature-gates` 的对外可见变更。格式参考
[Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本遵循
[SemVer](https://semver.org/lang/zh-CN/)。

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

[0.1.0]: https://github.com/crochee/feature-gates/releases/tag/v0.1.0
