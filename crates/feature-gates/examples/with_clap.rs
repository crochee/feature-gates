//! clap 集成：`--feature-gates` 与环境变量 `FEATURE_GATES` 走同一个 `FromStr`。
//!
//! ```bash
//! cargo run -p feature-gates --example with_clap -- --feature-gates=CompactHashCheck=true
//! FEATURE_GATES=LeaseCheckpoint=false cargo run -p feature-gates --example with_clap
//! cargo run -p feature-gates --example with_clap -- --feature-gates=Nope=true   # clap 报错，exit 2
//! ```

use clap::Parser;
use feature_gates::{FeatureGate, FeatureSet, Mask};

/// 应用级 Feature：每个变体带阶段，默认值与锁定由阶段决定。
#[derive(Debug, Clone, Copy, FeatureSet)]
pub enum AppFeatures {
    /// 是否开启 CompactHashCheck（Alpha 实验特性）
    #[stage(Alpha)]
    CompactHashCheck,
    /// 是否启用租约检查点（Beta，默认开启）
    #[stage(Beta)]
    LeaseCheckpoint,
    /// TxnModeWriteWithSharedBuffer（GA：恒为开启、自动锁定）
    #[stage(GA)]
    TxnModeWriteWithSharedBuffer,
}

#[derive(Parser, Debug)]
struct Args {
    /// 以逗号分隔的 `Name=true|false` 覆盖默认值；环境变量 `FEATURE_GATES` 同义，命令行优先。
    #[arg(long, env = "FEATURE_GATES")]
    feature_gates: Option<FeatureGate<AppFeatures>>,
}

fn main() {
    let args = Args::parse();
    // 命令行 > 环境变量 > 阶段默认值：clap 已经做完前两层，这里只落到默认值。
    let gate = args.feature_gates.unwrap_or_default();

    println!("{gate:?}");
    println!();

    if gate.is_enabled(AppFeatures::CompactHashCheck) {
        println!("-> CompactHashCheck experimental path");
    } else {
        println!("-> standard path");
    }

    if gate.is_enabled(AppFeatures::LeaseCheckpoint) {
        println!("-> lease checkpointing on");
    }

    // 批量组合查询：掩码只能由本 set 的 Feature 组成
    let mask = Mask::of(AppFeatures::CompactHashCheck) | Mask::of(AppFeatures::LeaseCheckpoint);
    if gate.any_enabled(mask) {
        println!("-> at least one analytics feature on");
    }

    // 元数据与遍历：阶段、版本、生效值
    for (feature, on) in gate.known_features() {
        let since = feature.since().unwrap_or("-");
        println!(
            "  {:<28} {:?} since {:<6} => {on}",
            feature.name(),
            feature.stage(),
            since
        );
    }
}
