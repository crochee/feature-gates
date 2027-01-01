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

// ───────────── 方式 A（推荐）：clap value_parser 一步到位 ─────────────
//
// `FeatureGate::<S>::parse` 本身就是 `fn(&str) -> Result<_, Error>`，clap 直接接受；
// 校验在参数解析阶段完成，args.feature_gates 直接是 FeatureGate，错误走 clap 标准格式。
#[derive(Parser)]
struct ArgsA {
    /// 切换到方式 B（仅用于演示，解析结果被忽略）
    #[arg(long = "use-b")]
    _use_b: bool,
    #[arg(long, value_parser = FeatureGate::<AppFeatures>::parse)]
    feature_gates: Option<FeatureGate<AppFeatures>>,
}

// ───────────── 方式 B：保留 String，在业务代码里分层叠加 ─────────────
//
// 适合多个来源（配置文件、环境变量、命令行）依次叠加，或想自定义错误处理：
// `builder.try_parse` 可反复调用，后一层覆盖前一层。
#[derive(Parser)]
struct ArgsB {
    /// 切换到方式 B（仅用于演示，解析结果被忽略）
    #[arg(long = "use-b")]
    _use_b: bool,
    #[arg(long)]
    feature_gates: Option<String>,
}

fn main() {
    // 默认走方式 A，可用 `--use-b` 切到方式 B
    let use_b = std::env::args().any(|a| a == "--use-b");

    let gate: FeatureGate<AppFeatures> = if use_b {
        let args = ArgsB::parse();
        let mut builder = AppFeatures::builder();
        if let Some(raw) = args.feature_gates.as_deref()
            && let Err(e) = builder.try_parse(raw)
        {
            eprintln!("feature gate parse failed: {e}");
            std::process::exit(1);
        }
        builder.build()
    } else {
        let args = ArgsA::parse();
        args.feature_gates.unwrap_or_default()
    };

    println!("{gate:?}");
    println!();

    if gate.is_enabled(AppFeatures::CompactHashCheck) {
        println!("-> CompactHashCheck experimental path");
    } else {
        println!("-> standard path");
    }

    if gate.is_enabled(AppFeatures::LeaseCheckpoint) {
        println!("-> lease checkpoint enabled");
    }

    // 批量组合查询：掩码只能由本 set 的 Feature 组成
    let mask = Mask::of(AppFeatures::CompactHashCheck) | Mask::of(AppFeatures::LeaseCheckpoint);
    if gate.any_enabled(mask) {
        println!("-> at least one experimental feature enabled");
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
