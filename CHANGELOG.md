# Changelog

本文件记录 `feature-gates` 的对外可见变更。格式参考
[Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本遵循
[SemVer](https://semver.org/lang/zh-CN/)。

## [0.1.0] — 未发布

仓库首次具备可发布状态的版本（此前只有 README 与 LICENSE）。

### Added

- `feature_set!` 宏：声明 Feature set，生成每个 Feature 的零大小类型、`Feature` 实现、
  set 的 `FeatureSet` 实现，以及 `FeatureGate<Set>` 上的 snake_case 访问器扩展 trait
  `<Set>Ext`。编译期校验：数量 ≤ 64、名字不重复、不与 `FeatureGate` 固有方法名冲突。
- `FeatureGateBuilder`：`try_parse` / `parse` / `try_parse_opt` / `parse_opt`，
  成功路径零堆分配，失败时 bits 原子不变，同名 last-write-wins。
- `FeatureGate<S>`：`#[repr(transparent)]` 的 `u64`，`Copy` + 无条件 `Send`/`Sync`；
  `is_enabled::<F>()`、`is_enabled_named`、`any_enabled`、`all_enabled`、
  `known_features`、`from_bits`、`bits`、`DEFAULT`、`parse`。
- `lock = true`：锁定 Feature 为默认值，覆盖即 `Error::LockedFeature`。
- `Error`：`UnknownFeature`（附已知项）、`InvalidFormat`、`LockedFeature`，
  实现 `Display` + `std::error::Error`。
- 可选 `clap` feature：`feature_gates_parser::<S>()` 作为 clap `value_parser` 工厂，
  解析阶段完成全部校验；库本身不依赖 clap。
- `examples/with_clap.rs`：方式 A（`value_parser`）与方式 B（`String` + `parse_opt`）。
- `benches/gate.rs`（criterion）与 `tests/zero_alloc.rs`（成功路径零堆分配门禁）。

[0.1.0]: https://github.com/crochee/feature-gates/releases/tag/v0.1.0
