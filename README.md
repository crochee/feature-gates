# feature-gates

etcd / Kubernetes 风格的 Feature Gate：`#[derive(FeatureSet)]` + 编译期索引 + `u64` bitset + clap 集成。

- 声明只需一个 enum 和每个变体的阶段：`#[stage(Alpha)]`。默认值与锁定由阶段决定，没有别的开关
- 零运行时依赖（编译期仅 syn / quote / proc-macro2），0–64 个 Feature
- `FeatureGate<S>` 是 `#[repr(transparent)]` 的 `u64`：`Copy`、无条件 `Send + Sync`
- **查询是热路径**：`is_enabled(Set::X)`、`any_enabled` / `all_enabled` 全部编译为一次位测试
- 解析 `--feature-gates=Name1=true,Name2=false`：零堆分配、失败时原子（bits 不变）、同名 last-write-wins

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

let gate = FeatureGate::<AppFeatures>::parse("CompactHashCheck=true,LeaseCheckpoint=false").unwrap();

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

`#[derive(FeatureSet)]` 只实现密封的 [`FeatureSet`]，并在 enum 上生成元数据方法（`ALL`、`name`、
`stage`、`since`、`default`）与 `builder()`。`Debug` / `Clone` / `Copy` 由你自己的 derive 提供，
enum 需要 `Copy`。

## 查询：全部是一次位测试

`FeatureGate` 只有一条不变量：**存储位里每个锁定位都等于它的默认值**。它由两个构造点
保证——`try_parse` 拒绝覆盖锁定项，`from_bits` 把锁定位归一化——所以任何查询都不需要
归一化：

| 查询 | 编译结果 |
|---|---|
| `gate.is_enabled(AppFeatures::X)` | 一次 `bit & mask != 0`；常量变体的掩码在编译期折叠成立即数 |
| `gate.any_enabled(mask)` / `all_enabled(mask)` | 同上，`mask: Mask<S>`，`const fn` |
| `gate.is_enabled_named(name)` | 名字查表 + 一次位测试 |
| `gate.known_features()` | 遍历 `S::ALL`，每项一次位测试，产出 `(S, bool)` |

`Mask<S>` 只能由该 set 自己的 Feature 组合（`Mask::of(S::X)`、`Mask::NONE`、`Mask::ALL`、`|`），
拿另一个 set 的 Feature 来查询是编译错误，而不是静默读到未定义的位。

按名查表按 set 大小在编译期选择策略：不超过 4 个 Feature 时线性扫描（约 1.4 ns），否则走
编译期构建的哈希索引（约 4.9 ns，与位置无关）。

## 解析

`FeatureGateBuilder::try_parse` 是唯一的解析原语，可反复调用、层层叠加，后一层覆盖前一层，
同一层内最后一对生效；任何一对非法都返回 [`Error`] 且 `builder` 保持不变。空输入
（`""`、`",,,"`、纯空白）是 no-op。

```rust
# use feature_gates::FeatureSet;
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

let mut builder = AppFeatures::builder();
builder.try_parse(config_file_gates).unwrap(); // 第一层：配置文件
builder.try_parse(cli_gates).unwrap(); // 第二层：命令行覆盖配置
let gate = builder.build();

assert!(!gate.is_enabled(AppFeatures::CompactHashCheck)); // 命令行覆盖了配置文件
assert!(!gate.is_enabled(AppFeatures::LeaseCheckpoint));
```

语法：`Name=true|false`，逗号分隔，`Name` 两端与值两端的空白会被裁剪。错误类型
`feature_gates::Error` 实现 `Display` + `std::error::Error`，覆盖未知 Feature（附已知项列表）、
格式错误、锁定项覆盖三种情况；`#[non_exhaustive]`，`match` 时请留通配分支。

## clap 集成

`FeatureGate::<S>::parse` 本身就是 `fn(&str) -> Result<FeatureGate<S>, Error>`，clap 直接接受；
库本身不依赖 clap，错误信息走 clap 标准格式。

```toml
[dependencies]
feature-gates = "0.1"
clap = { version = "4.6", features = ["derive"] }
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
    #[arg(long, value_parser = FeatureGate::<AppFeatures>::parse)]
    feature_gates: Option<FeatureGate<AppFeatures>>,
}

// 真实程序里用 `Args::parse()`；这里用 `parse_from` 便于演示
let args = Args::parse_from(["app", "--feature-gates=CompactHashCheck=true"]);
let gate = args.feature_gates.unwrap_or_default();
assert!(gate.is_enabled(AppFeatures::CompactHashCheck));
```

```text
$ app --feature-gates=Nope=true
error: invalid value 'Nope=true' for '--feature-gates <FEATURE_GATES>':
       unknown feature: Nope (known: CompactHashCheck, LeaseCheckpoint)
```

需要多个来源叠加时，参数保留为 `String`，在业务代码里用 `builder.try_parse` 逐层应用。

## 编译期保证

违规由 derive 在出错的 token 上报错（带 span），每条规则都有一个 `compile_fail` doctest
（见 [`FeatureSet`] 的文档，`cargo test --doc` 逐条验证）：

- 每个变体必须带 `#[stage(…)]`，阶段只能是 `Alpha` / `Beta` / `GA` / `Deprecated`
- `GA` 不能声明 `default`；`Deprecated` 必须声明 `default`
- `default` 只能是 `true` / `false`，`since` 只能是字符串；不认识的 key 报错
- Feature 数量 ≤ 64；变体必须无字段；enum 不能有泛型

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

`cargo bench --bench gate`（criterion 0.8 默认采样，rustc 1.101，x86_64 Linux 单机参考值）：

| 用例 | 时间 |
|---|---|
| `try_parse` 1 对 | 17 ns |
| `try_parse` 8 对 | 137 ns |
| `try_parse` 64 对 | 1.17 µs |
| `try_parse` 未知 Feature（错误路径） | 48 ns |
| `is_enabled(Set::X)`，常量变体 | 0.48 ns |
| `is_enabled(feature)`，运行时才知道的变体 | 0.85 ns |
| `any_enabled` / `all_enabled` | 0.73 ns |
| `known_features`（64 个 Feature） | 0.47 ns |
| `is_enabled_named`（≤ 4 个 Feature，线性扫描） | 1.4 ns |
| `is_enabled_named`（64 个 Feature，哈希索引，与位置无关） | 4.8 ns |
| `Debug` 格式化（64 个 Feature） | 0.99 µs |

成功解析与全部查询路径零堆分配（`tests/zero_alloc.rs` 以计数分配器门禁）。

## 运行示例

`crates/feature-gates/examples/with_clap.rs` 演示 clap 集成与多来源叠加，`--use-b` 切换：

```bash
cargo run --example with_clap
cargo run --example with_clap -- --feature-gates=CompactHashCheck=true
cargo run --example with_clap -- --feature-gates=Nope=true          # clap 报错，exit 2
cargo run --example with_clap -- --use-b --feature-gates=Nope=true  # 业务代码处理错误，exit 1
```

## 测试

```bash
cargo test --workspace     # 单元 + 零分配门禁 + doctest（含 compile_fail 保证）
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## License

MIT，见 [LICENSE](https://github.com/crochee/feature-gates/blob/master/LICENSE)。
