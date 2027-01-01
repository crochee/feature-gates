# feature-gates

etcd / Kubernetes 风格 Feature Gate：编译期索引 + `u64` bitset + clap 集成。

## Commands

- install: `cargo fetch`
- test: `cargo test`（核心库）；`cargo test --features clap`（含 clap value_parser）
- lint: `cargo clippy --all-targets --all-features -- -D warnings`
- fmt: `cargo fmt --all`
- bench: `cargo bench --bench gate`
- package: `cargo package --locked --all-features`
- supply chain: `cargo deny check`、`cargo audit --deny warnings`

## Test seams

- 单个用例：`cargo test --lib parse_atomic_on_error`
- 零堆分配不变量：`cargo test --test zero_alloc`（计数分配器 + 错误路径阳性对照）
- 文档示例：`cargo test --doc`
- MSRV（= 最新 stable，当前 1.101，edition 2024）：`cargo +1.101.0 check --lib --all-features`
- 全量门禁：`cargo test --all-features && cargo clippy --all-targets --all-features -- -D warnings`

## Key patterns

- `FeatureGate<S>` 是 `#[repr(transparent)]` 的 `u64`；`PhantomData<fn() -> S>` 让
  auto traits 与 `S` 无关，`Clone`/`Copy` 手写从而不要求 `S: Copy`。
- 访问器由 `feature_set!` 生成为扩展 trait `<Set>Ext`，**不是** inherent impl：
  `FeatureGate` 定义在本 crate，下游写 inherent impl 会 E0116。因此访问器不是
  `const fn`；const 上下文用 `gate.is_enabled::<F>()`。
- 成功解析路径必须零堆分配（`tests/zero_alloc.rs` 门禁）；错误路径才分配
  （`Error` 持有 `String`/`Vec`）。
- 解析是原子的：先在两个 `u64` 寄存器累积，全部校验通过才写回 `self.bits`。
- 锁定 Feature 的生效值只在查询时归一化（`is_enabled` / `is_enabled_named` /
  `known_features`）；`bits()` / `any_enabled` / `all_enabled` 走裸位。
- 库不依赖 clap：`clap` feature 只 gate `feature_gates_parser`，启用方自带 clap。

## 性能基线

`cargo bench --bench gate`（criterion 0.8.2，rustc 1.101.0 / edition 2024，64 个 Feature，
x86_64 Linux，单机参考值）：

| 用例 | 时间 |
|---|---|
| `try_parse` 1 对 | 20.6 ns |
| `try_parse` 8 对 | 256 ns |
| `try_parse` 64 对 | 7.93 µs |
| `try_parse` 未知 Feature（错误路径） | 87.4 ns |
| `is_enabled::<F>()` / 访问器 | ~0.48 ns |
| `any_enabled` / `all_enabled` | ~0.73 ns |
| `is_enabled_named` 首个 / 末个 | 2.9 ns / 178 ns |
| `Debug` 格式化 | 1.88 µs |

名字查询与解析都是对 `META` 的线性扫描（解析整体 O(n²)），Feature 数量是主要成本；
批量位运算查询与 Feature 数量无关。

## Known constraints

- 包名原为 `feature-gate`，crates.io 上该名字归 `sunsided` 所有（0.1.1，未 yank，
  `cargo publish` 会直接拒绝），因此改名为 `feature-gates`（crates.io 上可用）。
  GitHub 仓库已改名为 `crochee/feature-gates`，`repository` 字段指向它。
- 唯一运行时依赖 `paste` 已停止维护（RUSTSEC-2024-0436，无修复版本、无已知漏洞，
  仅编译期 proc-macro）。`deny.toml` 与 CI 显式忽略该 advisory；去掉它需要放弃宏生成的
  snake_case 访问器。
- 许可证：MIT（`LICENSE`）。
- `feature_set!` 生成的访问器不是 `const fn`（见 Key patterns）。
- `rust-version` 跟随最新 stable（当前 1.101，edition 2024）。本机默认工具链若更旧
  （如 1.100.1），cargo 会因 `rust-version` 拒绝构建，需显式 `cargo +stable`。

## Agent skills

- Issue 跟踪：GitHub Issues（`crochee/feature-gates`）；无 `docs/agents/`。
- 领域术语见 `CHANGELOG.md` 与 `README.md`；无独立 `GLOSSARY.md`。
