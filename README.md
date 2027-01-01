# feature-gates

etcd / Kubernetes 风格的 Feature Gate：编译期索引 + `u64` bitset + clap 集成。

- 零运行时依赖（仅 `paste`），Feature 名与默认值在编译期展开
- 工具链：Rust 1.101+（edition 2024；`rust-version` 跟随最新 stable）
- `FeatureGate<S>` 是 `#[repr(transparent)]` 的 `u64`：`Copy`、无条件 `Send + Sync`
- 解析 `--feature-gates=Name1=true,Name2=false`：零堆分配、失败时原子（bits 不变）、同名 last-write-wins
- `lock = true` 的 Feature 锁定为默认值，覆盖即报错

## 快速开始

```rust
use feature_gates::{feature_set, Feature, FeatureGate};

feature_set! {
    pub struct AppFeatures;

    /// 是否开启 CompactHashCheck（Alpha 实验特性）
    CompactHashCheck => (Alpha, false),
    /// 是否启用租约检查点（Beta）
    LeaseCheckpoint => (Beta, true),
    /// TxnModeWriteWithSharedBuffer（GA，锁定为 true）
    TxnModeWriteWithSharedBuffer => (GA, true, lock = true),
}

let gate = AppFeatures::builder()
    .parse("CompactHashCheck=true,LeaseCheckpoint=false")?
    .build();

assert!(gate.compact_hash_check());
assert!(!gate.lease_checkpoint());
assert!(gate.txn_mode_write_with_shared_buffer()); // 锁定项恒为默认值

// 批量组合查询
let mask = CompactHashCheck::MASK | LeaseCheckpoint::MASK;
assert!(gate.any_enabled(mask));
```

访问器由宏生成的扩展 trait `<Set>Ext` 提供（如 `AppFeaturesExt`），因此 `feature_set!`
所在模块即作用域内；const 上下文请用 `gate.is_enabled::<CompactHashCheck>()`。

错误类型 `feature_gates::Error` 实现 `Display` + `std::error::Error`，覆盖未知 Feature
（附已知项列表）、格式错误、锁定项覆盖三种情况。

## clap 集成

`clap` 是可选 feature，**不引入 clap 依赖**：`feature_gates_parser::<S>()` 只返回
`fn(&str) -> Result<FeatureGate<S>, String>`，由使用方自己的 clap 通过 `value_parser`
接受。启用方需自行依赖 clap。

```toml
[dependencies]
feature-gates = { version = "0.1", features = ["clap"] }
clap = { version = "4.6", features = ["derive"] }
```

### 方式 A（推荐）：`value_parser` 一步到位

clap 在参数解析阶段完成全部校验（格式、Feature 名、`LockToDefault`），失败即报错退出；
`args.feature_gates` 直接是 `Option<FeatureGate<S>>`。

```rust
use clap::Parser;
use feature_gates::{feature_gates_parser, feature_set, FeatureGate};

feature_set! {
    pub struct AppFeatures;
    CompactHashCheck => (Alpha, false),
    LeaseCheckpoint => (Beta, true),
}

#[derive(Parser)]
struct Args {
    #[arg(long, value_parser = feature_gates_parser::<AppFeatures>())]
    feature_gates: Option<FeatureGate<AppFeatures>>,
}

let args = Args::parse();
let gate = args.feature_gates.unwrap_or_default();
```

```text
$ app --feature-gates=Nope=true
error: invalid value 'Nope=true' for '--feature-gates <FEATURE_GATES>':
       未知的 feature: Nope。已知: CompactHashCheck, LeaseCheckpoint
```

### 方式 B：保留 `String` + `parse_opt`

不需要 `clap` feature，校验发生在业务代码里，适合多层来源叠加
（`try_parse_opt` / `try_parse` 可反复应用）或自定义错误处理。

```rust
#[derive(Parser)]
struct Args {
    #[arg(long)]
    feature_gates: Option<String>,
}

let args = Args::parse();
let gate = AppFeatures::builder()
    .parse_opt(args.feature_gates.as_deref())?
    .build();
```

| | 方式 A：`value_parser` | 方式 B：`String` + `parse_opt` |
|---|---|---|
| clap feature | 需要 | 不需要 |
| 校验时机 | clap 解析阶段（fail fast） | 业务代码调用时 |
| 结果类型 | `Option<FeatureGate<S>>` | `Option<String>` |
| 错误信息 | clap 标准格式（含 `--help` 集成） | 自定义 |
| 扩展性 | 单来源 | 可多层叠加 |

## 运行示例

`examples/with_clap.rs` 同时演示两种方式，`--use-b` 切到方式 B。示例声明了
`required-features = ["clap"]`，命令需带 `--features clap`：

```bash
# 默认值
cargo run --features clap --example with_clap

# 显式开启 / 关闭默认开启的 Beta
cargo run --features clap --example with_clap -- --feature-gates=CompactHashCheck=true
cargo run --features clap --example with_clap -- --feature-gates=LeaseCheckpoint=false

# 覆盖锁定 Feature：clap 在解析阶段就拒绝（exit 2）
cargo run --features clap --example with_clap -- --feature-gates=TxnModeWriteWithSharedBuffer=false

# 未知 Feature：clap 报错并列出已知项（exit 2）
cargo run --features clap --example with_clap -- --feature-gates=Nope=true

# 方式 B：业务代码处理错误（exit 1）
cargo run --features clap --example with_clap -- --use-b --feature-gates=Nope=true
```

## 测试

```bash
cargo test                    # 纯核心库
cargo test --features clap    # 含 clap value_parser 测试
cargo clippy --all-targets --features clap
```

## License

MIT，见 [LICENSE](LICENSE)。
