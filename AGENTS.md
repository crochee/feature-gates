# feature-gates

etcd / Kubernetes 风格 Feature Gate：编译期索引 + `u64` bitset + clap 集成。

## Commands

- install: `cargo fetch`
- test: `cargo test --all-features`（单元 + 零分配门禁 + doctest，含 compile_fail 保证）
- lint: `cargo clippy --all-targets --all-features -- -D warnings`
- fmt: `cargo fmt --all`
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features`
- bench: `cargo bench --bench gate`
- package: `cargo package --locked --all-features`
- supply chain: `cargo deny check`、`cargo audit --deny warnings --ignore RUSTSEC-2024-0436`
- public-api: `cargo +nightly public-api --all-features --simplified > public-api.txt`（需
  `cargo install cargo-public-api --locked`；CI 固定 0.53.0 + nightly-2026-11-23：输出含 nightly
  独有的 auto trait，任一变化基线就漂，升级时用同一组合重新生成）

## Test seams

- 单个用例：`cargo test --lib parse_atomic_on_error`
- 编译期保证：`cargo test --doc`（`feature_set!` 文档里的 17 条 `compile_fail` doctest）
- 零堆分配不变量：`cargo test --test zero_alloc`（计数分配器 + 错误路径阳性对照）
- MSRV（= 最新 stable，当前 1.101，edition 2024）：`cargo +1.101.0 check --lib --all-features`
- 全量门禁：`cargo test --all-features && cargo clippy --all-targets --all-features -- -D warnings`
- 公开 API 基线：`cargo +nightly public-api --all-features --simplified | diff -u public-api.txt -`
  （改公开 API 后重新生成基线并一起提交，CI 的 `public-api` job 跑的就是这条）

## Key patterns

- 唯一不变量：**存储位里每个锁定位都等于默认值**，只在两个构造点保证——`try_parse` 拒绝覆盖
  锁定项、`from_bits` 归一化（`docs/adr/0001-lock-invariant-at-construction.md`）。
  因此所有查询都是对存储位的纯位测试；不要在查询路径上加任何归一化运算。
- `Feature` / `FeatureSet` 密封，只有 `feature_set!` 能实现；每个 Feature 的常量按名从 set 的
  `META` 派生（const fn），`FeatureSet` 只要求 `META`（`docs/adr/0002-sealed-traits-single-source.md`）。
- 查询绑定到 set：`is_enabled::<F: FeatureOf<S>>()`，批量查询收 `Mask<S>`（只能由本 set 的
  Feature 组成），跨 set 查询是编译错误。
- 按名查表在编译期选策略：≤ `LINEAR_SCAN_MAX`（4）个 Feature 线性扫描，否则走 const 构建
  的哈希索引 `NameIndex`（探测窗口 `next_pow2(4·n)`，夹在 8–256）。
- `FeatureGate<S>` 是 `#[repr(transparent)]` 的 `u64`；`PhantomData<fn() -> S>` 让 auto traits
  与 `S` 无关，`Clone`/`Copy` 手写从而不要求 `S: Copy`。
- 访问器是宏生成的扩展 trait `<Set>Ext`（下游不能写 inherent impl，E0116），不是 `const fn`；
  const 上下文用 `gate.is_enabled::<F>()`。
- 解析原语只有 `FeatureGateBuilder::try_parse`；`FeatureGate::parse` 委托给它，并直接充当
  clap 的 `value_parser`（库不依赖 clap）。
- 成功解析路径必须零堆分配（`tests/zero_alloc.rs`）；错误路径才分配。解析是原子的：先在两个
  `u64` 寄存器累积，全部校验通过才写回 `self.bits`。
- 宏里的 `RESERVED` 清单抄的是 `FeatureGate` 固有方法名；给 `FeatureGate` 加固有方法时必须
  同步它，并为新名字加一条 `compile_fail` doctest。
- 阶段决定默认值与锁定（`__resolve_default` / `__stage_locked`）：`Name => (Stage)` 即可，Alpha 默认
  false、Beta / GA 默认 true，GA / Deprecated 锁定；Deprecated 必须写默认值；宏语法没有 `lock`。
  基准与零分配  夹具的输入串要改写这些位，所以合成 Feature 别用 `GA` / `Deprecated`；改阶段标签
  不动位布局与基线。
- Feature 上只接受 doc 注释与可选的 `#[since = "…"]`（doc 在前）：`macro_rules!` 看不进 `meta`
  片段，无法从任意属性里挑出 `#[since]`，所以没有通用的属性透传。

## 性能基线

`cargo bench --bench gate`（criterion 0.8 默认采样，rustc 1.101 / edition 2024，x86_64 Linux，
单机参考值；除注明外为 64 个 Feature 的 set）：

|用例|时间|
|---|---|
|`try_parse` 1 对|17.9 ns|
|`try_parse` 8 对|139 ns|
|`try_parse` 64 对|1.19 µs|
|`try_parse` 未知 Feature（错误路径）|50 ns|
|`is_enabled::<F>()` / 访问器|0.48 ns|
|`any_enabled` / `all_enabled`|0.73 ns|
|`is_enabled_named` 首 / 末（哈希索引）|4.9 / 4.8 ns|
|`is_enabled_named` 首 / 末 / 未知（4 个，线性扫描）|1.4 / 1.4 / 1.2 ns|
|`Debug` 格式化|1.05 µs|

解析成本与 Feature 数量成正比（每对一次哈希查表加位运算）；批量位运算查询与 Feature 数量无关。
改动解析、按名查表或 `Debug` 之后重跑基准，与上表对比。

## Known constraints

- 包名必须是 `feature-gates`：`feature-gate` 在 crates.io 上归 `sunsided` 所有（0.1.1，未 yank），
  用它 `cargo publish` 会直接拒绝。GitHub 仓库为 `crochee/feature-gates`，`repository` 字段指向它。
- 唯一运行时依赖 `paste` 已停止维护（RUSTSEC-2024-0436，无修复版本、无已知漏洞，
  仅编译期 proc-macro）。`deny.toml` 与 CI 显式忽略该 advisory；去掉它需要放弃宏生成的
  snake_case 访问器。
- 许可证：MIT（`LICENSE`）。
- `rust-version` 跟随最新 stable（当前 1.101，edition 2024）。本机默认工具链若更旧
  （如 1.100.1），cargo 会因 `rust-version` 拒绝构建，需显式 `cargo +stable`。
- CI 的触发分支是 `master`（`push` / `pull_request` / 每周 schedule）；`test` job 跑
  ubuntu / macos / windows 矩阵，`public-api` job 固定 nightly-2026-11-23 与 cargo-public-api 0.53.0。
- Feature 数量范围 0–64，通常很少；边界 0、1、64、65 都有测试或 compile_fail doctest。

## Agent skills

- Issue 跟踪：GitHub Issues（`crochee/feature-gates`）；无 `docs/agents/`。
- 领域术语见 `GLOSSARY.md`；决策记录见 `docs/adr/`。
