# feature-gates

etcd / Kubernetes 风格 Feature Gate：`#[derive(FeatureSet)]` + 编译期索引 + 宽度自适应的位集 + clap 集成。
Cargo workspace（`crates/` 布局）：`crates/feature-gates`（库）与 `crates/feature-gates-derive`（proc-macro）。
公开面刻意收敛（ADR 0006）：加公开项前先问能不能是 derive 生成的方法或隐藏项。

## Commands

- install: `cargo fetch`
- test: `cargo test --workspace --all-features`（单元 + 零分配门禁 + doctest，含 compile_fail 保证）
- lint: `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- fmt: `cargo fmt --all`
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`
- bench: `cargo bench -p feature-gates --bench gate`
- package: `cargo package -p feature-gates-derive --locked && cargo package -p feature-gates --locked --all-features --list`
  （库依赖的 derive 未发布时无法完整验证；发布 derive 后再 `cargo package -p feature-gates --locked --all-features`）
- supply chain: `cargo deny check`、`cargo audit --deny warnings`
- semver: `cargo semver-checks -p feature-gates --baseline-rev v0.2.0`（需
  `cargo install cargo-semver-checks --locked`；CI 的 `semver` job 与最新 tag 对比，HEAD 即最新 tag 时跳过）
- public-api: `cargo +nightly public-api -p feature-gates --all-features --simplified > public-api.txt`（需
  `cargo install cargo-public-api --locked`；CI 固定 0.53.0 + nightly-2026-11-23：输出含 nightly
  独有的 auto trait，任一变化基线就漂，升级时用同一组合重新生成）

## Test seams

- 单个用例：`cargo test -p feature-gates --test gate parse_atomic_on_error`
- derive 规则：`cargo test -p feature-gates-derive`（纯 syn 解析的单元测试，每条错误规则一个用例）
- 编译期保证：`cargo test --doc -p feature-gates`（`FeatureSet` 文档 5 条 + `Error` 1 条 `compile_fail` doctest）
- 零堆分配不变量：`cargo test -p feature-gates --test zero_alloc`（计数分配器 + 错误路径阳性对照）
- 纯内部检查（哈希质量、索引窗口）：`cargo test -p feature-gates --lib`
- MSRV（= 最新 stable，当前 1.101，edition 2024）：`cargo +1.101.0 check --workspace --lib --all-features`
- 公开 API 基线：`cargo +nightly public-api -p feature-gates --all-features --simplified | diff -u public-api.txt -`
  （改公开 API 后重新生成基线并一起提交，CI 的 `public-api` job 跑的就是这条）
- 全量门禁：`cargo test --workspace --all-features && cargo clippy --workspace --all-targets --all-features -- -D warnings`

## Key patterns

- 唯一不变量：**存储位里每个锁定位都等于默认值**，只在两个构造点保证——`try_parse` 拒绝覆盖
  锁定项、`from_bits` 归一化（`docs/adr/0001-lock-invariant-at-construction.md`）。
  因此所有查询都是对存储位的纯位测试；不要在查询路径上加任何归一化运算。
- `FeatureSet` 密封（私有 supertrait `__sealed::Sealed`），只有 `#[derive(FeatureSet)]` 能实现。
  derive 只生成隐藏的 `Bits` / `META` / `ALL` / `DEFAULT_BITS` / `LOCKED_MASK` / `LOCKED_ON_BITS` /
  `NAME_INDEX` / `bit` 和 enum 上的 `ALL` / `name` / `stage` / `since` / `enabled_by_default`；
  不生成 `Debug` / `Clone` / `Copy`（会与用户自己的 derive 冲突）。
- 阶段规则只在 derive 里写一次：Alpha 默认 false、Beta / GA 默认 true，GA / Deprecated 锁定，
  Deprecated 必须写 `default`；违规以带 span 的 proc-macro 诊断报出。库只读 `META`，不做校验。
- derive 与库之间的契约全是隐藏项：`__sealed::Sealed`、`Meta`（全 pub 字段，**不能**
  `non_exhaustive`——derive 在另一个 crate 里用字面量构造它）、`Bit` / `Bits` trait、
  `FeatureSet` 的关联类型与常量。改任何一个都要同时改 `crates/feature-gates-derive`，并重跑两边的测试。
- 位集宽度随变体数自适应：≤ 64 个 Feature 为 `u64`，否则 `[u64; N]`；上限 256 来自名字索引
  （`[u16; 1024]`，每 Feature 4 槽）。`u64` 情形单态化后 `word` 恒为 0 被折叠，与手写位运算同指令。
- 查询绑定到 set：`is_enabled(S::X)`、`Mask<S>` 只能由本 set 的 Feature 组成，跨 set 查询是类型错误。
  查询经过 `Bits` trait，stable 上 const fn 不能调 trait 方法：`const` 上下文只剩 `DEFAULT`。
- `is_enabled` 的热路径依赖内联：`bit()` 是 derive 生成的 `match`，常量变体下 LLVM 折叠成立即数。
  改动 `is_enabled` / `bit` / `Bits` 后重跑 `query/is_enabled_const`，预算 0.48 ns。
- 按名查表在编译期选策略：≤ `LINEAR_SCAN_MAX`（4）个 Feature 线性扫描，否则走 const 构建
  的哈希索引 `NameIndex<N>`（`N = next_pow2(4·n)` 夹在 8–1024，由 derive 选定；表大小随 set
  自适应——固定 1024 槽让 64 个 Feature 的按名查询慢 12%）。`lookup` 是 derive 生成的 trait
  方法（关联常量的类型不能依赖 `Self`，所以索引是 enum 上的隐藏 inherent 常量 `__NAME_INDEX`）。
- `Meta.word` 是 `u8`：`usize` 会让行从 32 字节涨到 40，64 对解析慢 4%。
- 名字哈希有两份：`hash_name`（const，建索引用）与 `hash_name_rt`（运行时探测用），算术逐位相同，
  `hash_runtime_matches_const` 门禁。const 版本逐字节拼 8 字节字，LLVM 不会把它变成 64 位加载
  （112 条指令、不能内联）；运行时版本用 `as_chunks::<8>()`，编译成 `xorq 8(%rdi)` 式的真加载，
  短名字快 2 倍、64 对解析快 10%。改哈希时两份一起改。
- `FeatureGate<S>` 是 `#[repr(transparent)]` 的 `S::Bits`；`PhantomData<fn() -> S>` 让 auto traits
  与 `S` 无关，`Clone`/`Copy` 手写从而不要求 `S: Copy`。
- 解析原语只有 `FeatureGate::with_overrides`（按值、原子）；`FromStr` 是 `DEFAULT` 加一层，
  也是 clap 的入口（`FromStr` 自动成为 value parser，库不依赖 clap）。
- 成功解析路径必须零堆分配（`tests/zero_alloc.rs`）；错误路径才分配。解析是原子的：先在两个
  位集寄存器累积，全部校验通过才构造返回值。
- 基准与零分配夹具里的合成 Feature 别用 `GA` / `Deprecated`：它们会被自动锁定，而夹具的输入串
  要改写这些位；改阶段标签不动位布局与基线。

## 性能基线

`cargo bench -p feature-gates --bench gate`（criterion 0.8 默认采样，rustc 1.101 / edition 2024，
x86_64 Linux，单机参考值；除注明外为 64 个 Feature 的 set）：

|用例|时间|
|---|---|
|`try_parse` 1 对|15.9 ns|
|`try_parse` 8 对|130 ns|
|`try_parse` 64 对|1.12 µs|
|`try_parse` 70 对（`[u64; 2]`）|1.34 µs|
|`try_parse` 未知 Feature（错误路径）|51 ns|
|`is_enabled(S::X)`，常量变体|0.48 ns|
|`is_enabled(feature)`，运行时才知道的变体|0.88 ns|
|`any_enabled` / `all_enabled`|0.73 ns|
|`known_features`（64 个）|0.48 ns|
|`is_enabled_named` 首 / 末（哈希索引）|4.0 / 3.8 ns|
|`is_enabled_named` 首 / 末 / 未知（4 个，线性扫描）|1.55 / 1.57 / 1.24 ns|
|`Debug` 格式化|1.09 µs|
|70 个 Feature（`[u64; 2]`）：`is_enabled` 常量 / 运行时 / `any_enabled` / `is_enabled_named`|0.49 / 1.22 / 1.04 ns / 4.4 ns|

解析成本与 Feature 数量成正比（每对一次哈希查表加位运算）；批量位运算查询与 Feature 数量无关。
改动解析、按名查表、`is_enabled` 或 `Debug` 之后重跑基准，与上表对比。

## Known constraints

- 包名必须是 `feature-gates`：`feature-gate` 在 crates.io 上归 `sunsided` 所有（0.1.1，未 yank），
  用它 `cargo publish` 会直接拒绝。GitHub 仓库为 `crochee/feature-gates`，`repository` 字段指向它。
- 发布顺序：先 `feature-gates-derive`，再 `feature-gates`；两者版本号同步，库的依赖
  `version` 必须等于 derive 已发布的版本。打 tag `vX.Y.Z` 在两个 crate 发布之后：CI 的 `semver`
  job 以最新 tag 为基线，tag 必须指向已发布的 commit。
- 编译期依赖 syn / quote / proc-macro2 声明在根 `Cargo.toml` 的 `[workspace.dependencies]`
  （`default-features = false`）；运行时零依赖。derive 展开的代码引用 `::feature_gates` 路径，
  下游不能给依赖改名（与 serde 相同的约定）。
- 许可证：MIT（`LICENSE`）。
- `rust-version` 跟随最新 stable（当前 1.101，edition 2024）。本机默认工具链若更旧
  （如 1.100.1），cargo 会因 `rust-version` 拒绝构建，需显式 `cargo +stable`。
- CI 的触发分支是 `master`（`push` / `pull_request` / 每周 schedule）；`test` job 跑
  ubuntu / macos / windows 矩阵，`public-api` job 固定 nightly-2026-11-23 与 cargo-public-api 0.53.0。
- Feature 数量范围 0–256，通常很少；边界 0、1、64、65、128、129、256、257 都有测试或 compile_fail doctest。

## Agent skills

- Issue 跟踪：GitHub Issues（`crochee/feature-gates`）；无 `docs/agents/`。
- 领域术语见 `GLOSSARY.md`；决策记录见 `docs/adr/`。
