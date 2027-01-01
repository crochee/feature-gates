# feature-gates

[![crates.io](https://img.shields.io/crates/v/feature-gates)](https://crates.io/crates/feature-gates)
[![docs.rs](https://docs.rs/feature-gates/badge.svg)](https://docs.rs/feature-gates)
[![CI](https://github.com/crochee/feature-gates/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/crochee/feature-gates/actions/workflows/ci.yml)
[![MIT](https://img.shields.io/crates/l/feature-gates)](https://github.com/crochee/feature-gates/blob/master/LICENSE)

etcd / Kubernetes 风格的 Feature Gate：`#[derive(FeatureSet)]` + 编译期索引 + 位集宽度自适应 + clap 集成。

Startup feature gates for Rust, the way etcd and Kubernetes do them: declare an enum, parse
`--feature-gates=Name=true` once at boot, then query with a single bit test. Zero runtime dependencies.

- 声明只需一个 enum 和每个变体的阶段：`#[stage(Alpha)]`。默认值与锁定由阶段决定，没有别的开关
- 零运行时依赖（编译期仅 syn / quote / proc-macro2）；0–256 个 Feature，位集 ≤ 64 个时就是单个 `u64`
- `FeatureGate<S>` 是 `#[repr(transparent)]` 的位集：`Copy`、无条件 `Send + Sync`
- **查询是热路径**：`is_enabled(Set::X)`、`any_enabled` / `all_enabled` 全部编译为一次位测试
- 解析 `--feature-gates=Name1=true,Name2=false`：零堆分配、失败时原子、同名 last-write-wins

## 适用范围

它回答的是「这条代码路径在这个二进制里是否激活」：值在启动时由运维经 `--feature-gates`
一次性确定，进程生命周期内不变，用来让一条代码路径跨版本渐进启用。相邻工具解决的是别的问题：

- Cargo feature 决定代码是否**编入**，不是运行时是否激活；
- `bitflags` 提供位标志运算，没有名字注册表、`--feature-gates` 解析与锁定语义；
- Unleash / ConfigCat / OpenFeature 等 SDK 按用户、百分比、上下文在运行时动态评估并热更新。

## 快速开始

```rust
use feature_gates::{FeatureGate, FeatureSet, Mask};

/// 应用级 Feature。
#[derive(Debug, Clone, Copy, FeatureSet)]
pub enum AppFeatures {
    /// 是否开启 CompactHashCheck（Alpha 实验特性）
    #[stage(Alpha)]
    CompactHashCheck,
    /// 是否启用租约检查点（Beta，默认开启）
    #[stage(Beta, since = "1.4.0")]
    LeaseCheckpoint,
    /// TxnModeWriteWithSharedBuffer（GA：恒为开启、自动锁定）
    #[stage(GA)]
    TxnModeWriteWithSharedBuffer,
}

let gate: FeatureGate<AppFeatures> = "CompactHashCheck=true,LeaseCheckpoint=false".parse().unwrap();

assert!(gate.is_enabled(AppFeatures::CompactHashCheck));
assert!(!gate.is_enabled(AppFeatures::LeaseCheckpoint));
assert!(gate.is_enabled(AppFeatures::TxnModeWriteWithSharedBuffer)); // 锁定项恒为默认值

// 批量组合查询：掩码只能由本 set 的 Feature 组成
let mask = Mask::of(AppFeatures::CompactHashCheck) | Mask::of(AppFeatures::LeaseCheckpoint);
assert!(gate.any_enabled(mask));

// 按名查询（配置、日志、HTTP 参数等运行时才知道的名字）
assert_eq!(gate.is_enabled_named("LeaseCheckpoint"), Some(false));
assert_eq!(gate.is_enabled_named("Nope"), None);

// 元数据是 enum 上的方法
assert_eq!(AppFeatures::LeaseCheckpoint.since(), Some("1.4.0"));
assert_eq!(gate.known_features().count(), 3);
```

## API 一览

整张公开面就这些：

| 项 | 用途 |
|---|---|
| `#[derive(FeatureSet)]` | 声明 Feature set；在 enum 上生成 `ALL`、`name`、`stage`、`since`、`enabled_by_default` |
| [`FeatureGate<S>`] | 生效值快照：`FromStr`、`DEFAULT`、`with_overrides`、`is_enabled`、`is_enabled_named`、`any_enabled` / `all_enabled`、`known_features`；`Copy` + `Debug` |
| [`Mask<S>`] | 批量查询的掩码：`of`、`NONE`、`\|` |
| [`Stage`] | `Alpha` / `Beta` / `GA` / `Deprecated` |
| [`Error`] | 解析错误：`UnknownFeature` / `InvalidFormat` / `LockedFeature` |

`Debug` / `Clone` / `Copy` 由你自己的 derive 提供，enum 需要 `Copy`。`FeatureSet` 是密封 trait，
只作为泛型边界存在，不需要实现它。

## 查询：全部是一次位测试

`FeatureGate` 只有一条不变量：**存储位里每个锁定位都等于它的默认值**。它由两个构造点
保证——`with_overrides` 拒绝覆盖锁定项，内部的 `from_bits` 把锁定位归一化——所以任何查询都
不需要归一化：

| 查询 | 编译结果 |
|---|---|
| `gate.is_enabled(AppFeatures::X)` | 一次 `bit & mask != 0`；常量变体的掩码在编译期折叠成立即数 |
| `gate.any_enabled(mask)` / `all_enabled(mask)` | 同上，`mask: Mask<S>` |
| `gate.is_enabled_named(name)` | 名字查表 + 一次位测试 |
| `gate.known_features()` | 遍历 `S::ALL`，每项一次位测试，产出 `(S, bool)` |

`Mask<S>` 只能由该 set 自己的 Feature 组合（`Mask::of(S::X)`、`Mask::NONE`、`|`），
拿另一个 set 的 Feature 来查询是编译错误，而不是静默读到未定义的位。

位集宽度随 Feature 数自适应：≤ 64 个是单个 `u64`，更多是 `[u64; N]`；`u64` 情形下字下标
恒为 0，单态化后与手写位运算是同一批指令。

按名查表按 set 大小在编译期选择策略：不超过 4 个 Feature 时线性扫描（约 1.4 ns），否则走
编译期构建的哈希索引（约 4.8 ns，与位置无关）。

## 解析

两个入口共用同一个解析原语：`raw.parse::<FeatureGate<S>>()` 从默认值出发解析一层；
`gate.with_overrides(raw)?` 在已有 gate 上再叠一层——后一层覆盖前一层，同一层内最后一对生效。
任何一对非法都返回 [`Error`] 且原 gate 不变。空输入（`""`、`",,,"`、纯空白）是 no-op。

```rust
# use feature_gates::{FeatureGate, FeatureSet};
/// 应用级 Feature。
#[derive(Clone, Copy, FeatureSet)]
pub enum AppFeatures {
    #[stage(Alpha)]
    CompactHashCheck,
    #[stage(Beta)]
    LeaseCheckpoint,
}

let config_file_gates = "CompactHashCheck=true";
let cli_gates = "LeaseCheckpoint=false,CompactHashCheck=false";

let gate = FeatureGate::<AppFeatures>::DEFAULT
    .with_overrides(config_file_gates)? // 第一层：配置文件
    .with_overrides(cli_gates)?; // 第二层：命令行覆盖配置

assert!(!gate.is_enabled(AppFeatures::CompactHashCheck)); // 命令行覆盖了配置文件
assert!(!gate.is_enabled(AppFeatures::LeaseCheckpoint));
# Ok::<(), feature_gates::Error>(())
```

语法：`Name=true|false`，逗号分隔，`Name` 两端与值两端的空白会被裁剪。错误类型
[`Error`] 实现 `Display` + `std::error::Error`，覆盖未知 Feature（附已知项列表）、格式错误、
锁定项覆盖三种情况；`#[non_exhaustive]`，`match` 时请留通配分支。

## clap 集成

`FeatureGate<S>` 实现了 `FromStr`，clap 的 derive 自动用它做 value parser；库本身不依赖 clap，
错误信息走 clap 标准格式。命令行与环境变量是 clap 的两个值来源，解析与校验走同一个
`FromStr`，所以 `env = "…"` 不需要任何额外代码，优先级由 clap 决定（命令行 > 环境变量 >
`unwrap_or_default()` 的阶段默认值）：

```toml
[dependencies]
feature-gates = "0.2"
clap = { version = "4.6", features = ["derive", "env"] }
```

```rust
use clap::Parser;
use feature_gates::{FeatureGate, FeatureSet};

#[derive(Clone, Copy, FeatureSet)]
pub enum AppFeatures {
    #[stage(Alpha)]
    CompactHashCheck,
    #[stage(Beta)]
    LeaseCheckpoint,
}

#[derive(Parser, Debug)]
struct Args {
    /// 以逗号分隔的 `Name=true|false` 覆盖默认值；环境变量同义，命令行优先。
    #[arg(long, env = "FEATURE_GATES")]
    feature_gates: Option<FeatureGate<AppFeatures>>,
}

// 真实程序里用 `Args::parse()`；这里用 `parse_from` 便于演示
let args = Args::parse_from(["app", "--feature-gates=CompactHashCheck=true"]);
let gate = args.feature_gates.unwrap_or_default();
assert!(gate.is_enabled(AppFeatures::CompactHashCheck));
```

```text
$ app --feature-gates=Nope=true
error: invalid value 'Nope=true' for '--feature-gates <FEATURE_GATES>': unknown feature: Nope (known: CompactHashCheck, LeaseCheckpoint)

For more information, try '--help'.
$ FEATURE_GATES=Nope=true app
error: invalid value 'Nope=true' for '--feature-gates <FEATURE_GATES>': unknown feature: Nope (known: CompactHashCheck, LeaseCheckpoint)

For more information, try '--help'.
```

需要多个来源叠加（配置文件 + 环境变量 + 命令行各自一层、后者覆盖前者）时，参数声明为
`String`，在业务代码里用 `with_overrides` 逐层应用：

```rust
# use feature_gates::{FeatureGate, FeatureSet};
# #[derive(Clone, Copy, FeatureSet)]
# pub enum AppFeatures {
#     #[stage(Alpha)]
#     CompactHashCheck,
#     #[stage(Beta)]
#     LeaseCheckpoint,
# }
use clap::Parser;

#[derive(Parser, Debug)]
struct Args {
    #[arg(long, env = "FEATURE_GATES")]
    feature_gates: Option<String>,
}

fn resolve(raw: Option<&str>) -> Result<FeatureGate<AppFeatures>, feature_gates::Error> {
    let config_file = "CompactHashCheck=true"; // 第一层：配置文件
    let mut gate = FeatureGate::<AppFeatures>::DEFAULT.with_overrides(config_file)?;
    if let Some(raw) = raw {
        gate = gate.with_overrides(raw)?; // 第二层：环境变量 / 命令行
    }
    Ok(gate)
}

let args = Args::parse_from(["app", "--feature-gates=LeaseCheckpoint=false"]);
let gate = resolve(args.feature_gates.as_deref())?;
assert!(gate.is_enabled(AppFeatures::CompactHashCheck));
assert!(!gate.is_enabled(AppFeatures::LeaseCheckpoint));
# Ok::<(), feature_gates::Error>(())
```

## 编译期保证

违规由 derive 在出错的 token 上报错（带 span），每条规则都有一个 `compile_fail` doctest
（见 [`FeatureSet`] 的文档，`cargo test --doc` 逐条验证）：

- 每个变体必须带 `#[stage(…)]`，阶段只能是 `Alpha` / `Beta` / `GA` / `Deprecated`
- `GA` 不能声明 `default`；`Deprecated` 必须声明 `default`
- `default` 只能是 `true` / `false`，`since` 只能是字符串；不认识的 key 报错
- Feature 数量 ≤ 256；变体必须无字段；enum 不能有泛型

`FeatureSet` 是密封 trait：只有 derive 能实现。位序号即声明顺序，库内部的 `META` 表与 enum
上的元数据方法由同一份声明生成，不可能漂移。

## 阶段与生命周期

对齐 etcd / Kubernetes：`Alpha`（实验，默认关）→ `Beta`（预发布，默认开）→ `GA`（正式，
自动锁定）→ **从 enum 中删除**。特性下线时用 `Deprecated`（自动锁定）保留名字过渡。

- 阶段决定默认值与锁定，在 derive 展开时生效、没有单独的开关：`Alpha` 默认关、`Beta` 默认开、
  `GA` 恒为开启且不可关闭，这三种只写 `#[stage(Stage)]`（偏离时再写 `default = …`，`GA` 不能写）；
  `Deprecated` 自动锁定，`default` 必须声明（已 GA 的特性为 `true`，已移除的为 `false`）。
- 可选的 `since = "1.4.0"`（`#[stage(Beta, since = "1.4.0")]`）记录 Feature 进入当前阶段的服务版本，
  由 `Feature::since()` 读出；纯元数据，不影响解析与查询。`until` 不用写：它是历史，由下一版的
  `since` 接替。
- 锁定之后的下一步是删除。删掉的 Feature 成为未知 Feature，解析报 `Error::UnknownFeature`
  （附已知项列表）——与 etcd / Kubernetes 移除 gate 后的行为一致。

## 性能

`cargo bench -p feature-gates --bench gate`（criterion 0.8 默认采样，rustc 1.101，x86_64 Linux
单机参考值；除注明外为 64 个 Feature 的 set）：

| 用例 | 时间 |
|---|---|
| `try_parse` 1 对 | 15.9 ns |
| `try_parse` 8 对 | 130 ns |
| `try_parse` 64 对 | 1.12 µs |
| `try_parse` 未知 Feature（错误路径） | 51 ns |
| `is_enabled(Set::X)`，常量变体 | 0.48 ns |
| `is_enabled(feature)`，运行时才知道的变体 | 0.88 ns |
| `any_enabled` / `all_enabled` | 0.73 ns |
| `known_features`（64 个 Feature） | 0.48 ns |
| `is_enabled_named`（≤ 4 个 Feature，线性扫描） | 1.55 ns |
| `is_enabled_named`（64 个 Feature，哈希索引，与位置无关） | 3.9 ns |
| `Debug` 格式化（64 个 Feature） | 1.09 µs |
| 70 个 Feature（`[u64; 2]`）：`is_enabled` 常量 / 运行时 / `any_enabled` | 0.48 / 1.23 / 1.01 ns |
| 70 个 Feature：`try_parse` 70 对 / `is_enabled_named` | 1.34 µs / 4.4 ns |

成功解析与全部查询路径零堆分配（`tests/zero_alloc.rs` 以计数分配器门禁）。

## 运行示例

`crates/feature-gates/examples/with_clap.rs` 演示 clap 集成与多来源叠加，`--use-b` 切换：

```bash
cargo run -p feature-gates --example with_clap
cargo run -p feature-gates --example with_clap -- --feature-gates=CompactHashCheck=true
cargo run -p feature-gates --example with_clap -- --feature-gates=Nope=true          # clap 报错，exit 2
cargo run -p feature-gates --example with_clap -- --use-b --feature-gates=Nope=true  # 业务代码处理错误，exit 1
```

## 测试

```bash
cargo test --workspace     # 单元 + 零分配门禁 + doctest（含 compile_fail 保证）
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## License

MIT，见 [LICENSE](https://github.com/crochee/feature-gates/blob/master/LICENSE)。
