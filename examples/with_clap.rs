use clap::Parser;
use feature_gates::{FeatureGate, Mask, feature_set};

feature_set! {
    pub struct AppFeatures;

    /// 是否开启 CompactHashCheck（Alpha 实验特性）
    CompactHashCheck => (Alpha, false),
    /// 是否启用租约检查点（Beta）
    LeaseCheckpoint => (Beta, true),
    /// TxnModeWriteWithSharedBuffer（GA，锁定为 true）
    TxnModeWriteWithSharedBuffer => (GA, true, lock = true),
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

// ───────────── 方式 B：保留 String，通过 builder.parse_opt 应用 ─────────────
//
// 不依赖 clap feature，适合多层来源（如未来扩展）或想在业务代码里自定义错误处理的场景。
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
        match AppFeatures::builder().parse_opt(args.feature_gates.as_deref()) {
            Ok(builder) => builder.build(),
            Err(e) => {
                eprintln!("Feature Gate 解析失败: {e}");
                std::process::exit(1);
            }
        }
    } else {
        let args = ArgsA::parse();
        args.feature_gates.unwrap_or_default()
    };

    println!("{gate:?}");
    println!();

    if gate.compact_hash_check() {
        println!("→ 走 CompactHashCheck 实验路径");
    } else {
        println!("→ 走标准路径");
    }

    if gate.lease_checkpoint() {
        println!("→ 启用租约检查点");
    }

    // 批量组合查询：掩码只能由本 set 的 Feature 组成
    let mask = Mask::<AppFeatures>::of::<CompactHashCheck>() | Mask::of::<LeaseCheckpoint>();
    if gate.any_enabled(mask) {
        println!("→ 至少一个分析特性开启");
    }
}
