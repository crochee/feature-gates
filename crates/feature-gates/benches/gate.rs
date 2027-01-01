//! 解析与查询热路径的基准。
//!
//! ```bash
//! cargo bench                      # 全部
//! cargo bench --bench gate -- parse
//! ```
//!
//! 关注点：`try_parse` 的吞吐应随输入长度线性增长且无堆分配（见
//! `tests/zero_alloc.rs`）；查询路径应被内联为位运算。

use std::fmt::Write as _;
use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use feature_gates::{FeatureGate, FeatureSet, Mask};

/// 64 个未锁定的 Feature：按名查询走哈希索引，`raw_pairs` 对每个都要改写位。
#[derive(Clone, Copy, FeatureSet)]
enum Big {
    #[stage(Alpha)]
    F00,
    #[stage(Beta)]
    F01,
    #[stage(Alpha)]
    F02,
    #[stage(Beta)]
    F03,
    #[stage(Alpha)]
    F04,
    #[stage(Beta)]
    F05,
    #[stage(Alpha)]
    F06,
    #[stage(Beta)]
    F07,
    #[stage(Alpha)]
    F08,
    #[stage(Beta)]
    F09,
    #[stage(Alpha)]
    F10,
    #[stage(Beta)]
    F11,
    #[stage(Alpha)]
    F12,
    #[stage(Beta)]
    F13,
    #[stage(Alpha)]
    F14,
    #[stage(Beta)]
    F15,
    #[stage(Alpha)]
    F16,
    #[stage(Beta)]
    F17,
    #[stage(Alpha)]
    F18,
    #[stage(Beta)]
    F19,
    #[stage(Alpha)]
    F20,
    #[stage(Beta)]
    F21,
    #[stage(Alpha)]
    F22,
    #[stage(Beta)]
    F23,
    #[stage(Alpha)]
    F24,
    #[stage(Beta)]
    F25,
    #[stage(Alpha)]
    F26,
    #[stage(Beta)]
    F27,
    #[stage(Alpha)]
    F28,
    #[stage(Beta)]
    F29,
    #[stage(Alpha)]
    F30,
    #[stage(Beta)]
    F31,
    #[stage(Alpha)]
    F32,
    #[stage(Beta)]
    F33,
    #[stage(Alpha)]
    F34,
    #[stage(Beta)]
    F35,
    #[stage(Alpha)]
    F36,
    #[stage(Beta)]
    F37,
    #[stage(Alpha)]
    F38,
    #[stage(Beta)]
    F39,
    #[stage(Alpha)]
    F40,
    #[stage(Beta)]
    F41,
    #[stage(Alpha)]
    F42,
    #[stage(Beta)]
    F43,
    #[stage(Alpha)]
    F44,
    #[stage(Beta)]
    F45,
    #[stage(Alpha)]
    F46,
    #[stage(Beta)]
    F47,
    #[stage(Alpha)]
    F48,
    #[stage(Beta)]
    F49,
    #[stage(Alpha)]
    F50,
    #[stage(Beta)]
    F51,
    #[stage(Alpha)]
    F52,
    #[stage(Beta)]
    F53,
    #[stage(Alpha)]
    F54,
    #[stage(Beta)]
    F55,
    #[stage(Alpha)]
    F56,
    #[stage(Beta)]
    F57,
    #[stage(Alpha)]
    F58,
    #[stage(Beta)]
    F59,
    #[stage(Alpha)]
    F60,
    #[stage(Beta)]
    F61,
    #[stage(Alpha)]
    F62,
    #[stage(Beta)]
    F63,
}

/// 4 个 Feature：`LINEAR_SCAN_MAX` 之下，按名查询走线性扫描。
#[derive(Clone, Copy, FeatureSet)]
enum Small {
    #[stage(Alpha)]
    Alpha,
    #[stage(Beta)]
    Beta,
    #[stage(GA)]
    GA,
    #[stage(Deprecated, default = false)]
    Dep,
}

/// 70 个 Feature：位集跨到第二个 `u64` 字，`F69` 落在第二个字里。
macro_rules! wide {
    ($($f:ident),* $(,)?) => {
        #[derive(Clone, Copy, FeatureSet)]
        enum Wide {
            $(#[stage(Alpha)] $f,)*
        }
    };
}
wide!(
    F00, F01, F02, F03, F04, F05, F06, F07, F08, F09, F10, F11, F12, F13, F14, F15, F16, F17, F18,
    F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35, F36, F37,
    F38, F39, F40, F41, F42, F43, F44, F45, F46, F47, F48, F49, F50, F51, F52, F53, F54, F55, F56,
    F57, F58, F59, F60, F61, F62, F63, F64, F65, F66, F67, F68, F69,
);

/// 前 `n` 个 Feature 拼成的 `--feature-gates` 输入。
fn raw_pairs(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        if i > 0 {
            s.push(',');
        }
        write!(s, "F{i:02}={}", i % 2 == 0).expect("write to String");
    }
    s
}

fn bench_parse(c: &mut Criterion) {
    let mut group = c.benchmark_group("try_parse");
    for n in [1usize, 8, 64] {
        let raw = raw_pairs(n);
        group.throughput(Throughput::Bytes(raw.len() as u64));
        group.bench_with_input(BenchmarkId::from_parameter(n), &raw, |b, raw| {
            b.iter(|| {
                black_box(
                    FeatureGate::<Big>::DEFAULT
                        .with_overrides(black_box(raw))
                        .expect("valid input"),
                )
            });
        });
    }
    group.finish();
    let raw = raw_pairs(70);
    c.bench_function("try_parse/wide_70", |b| {
        b.iter(|| {
            black_box(
                FeatureGate::<Wide>::DEFAULT
                    .with_overrides(black_box(&raw))
                    .expect("valid input"),
            )
        });
    });
}

fn bench_parse_error(c: &mut Criterion) {
    c.bench_function("try_parse/unknown_feature", |b| {
        b.iter(|| {
            black_box(
                FeatureGate::<Big>::DEFAULT
                    .with_overrides(black_box("Nope=true"))
                    .is_err(),
            )
        });
    });
}

fn bench_query(c: &mut Criterion) {
    let gate = FeatureGate::<Big>::DEFAULT
        .with_overrides(&raw_pairs(64))
        .expect("valid input");
    let mask = Mask::<Big>::of(Big::F00) | Mask::of(Big::F01) | Mask::of(Big::F62);
    let wide = FeatureGate::<Wide>::DEFAULT
        .with_overrides(&raw_pairs(70))
        .expect("valid input");
    let wide_mask = Mask::<Wide>::of(Wide::F69) | Mask::of(Wide::F01);

    c.bench_function("query/is_enabled", |b| {
        b.iter(|| black_box(gate.is_enabled(black_box(Big::F00))));
    });
    c.bench_function("query/is_enabled_const", |b| {
        b.iter(|| black_box(gate.is_enabled(Big::F00)));
    });
    c.bench_function("query/any_enabled", |b| {
        b.iter(|| black_box(gate.any_enabled(black_box(mask))));
    });
    c.bench_function("query/all_enabled", |b| {
        b.iter(|| black_box(gate.all_enabled(black_box(mask))));
    });
    c.bench_function("query/is_enabled_named/first", |b| {
        b.iter(|| black_box(gate.is_enabled_named(black_box("F00"))));
    });
    c.bench_function("query/is_enabled_named/last", |b| {
        b.iter(|| black_box(gate.is_enabled_named(black_box("F63"))));
    });
    c.bench_function("query/known_features", |b| {
        b.iter(|| black_box(gate.known_features().count()));
    });
    c.bench_function("format/debug", |b| {
        b.iter(|| black_box(format!("{:?}", gate)));
    });

    // 位集跨到第二个字：第二个字里的位与掩码。
    c.bench_function("wide/is_enabled_const", |b| {
        b.iter(|| black_box(wide.is_enabled(Wide::F69)));
    });
    c.bench_function("wide/is_enabled", |b| {
        b.iter(|| black_box(wide.is_enabled(black_box(Wide::F69))));
    });
    c.bench_function("wide/any_enabled", |b| {
        b.iter(|| black_box(wide.any_enabled(black_box(wide_mask))));
    });
    c.bench_function("wide/is_enabled_named/last", |b| {
        b.iter(|| black_box(wide.is_enabled_named(black_box("F69"))));
    });

    // 少量 Feature 的 set：按名查询走线性扫描（`LINEAR_SCAN_MAX` 之下）
    let small = FeatureGate::<Small>::DEFAULT;
    c.bench_function("query/is_enabled_named_small/first", |b| {
        b.iter(|| black_box(small.is_enabled_named(black_box("Alpha"))));
    });
    c.bench_function("query/is_enabled_named_small/last", |b| {
        b.iter(|| black_box(small.is_enabled_named(black_box("Dep"))));
    });
    c.bench_function("query/is_enabled_named_small/unknown", |b| {
        b.iter(|| black_box(small.is_enabled_named(black_box("Nope"))));
    });
}

criterion_group!(benches, bench_parse, bench_parse_error, bench_query);
criterion_main!(benches);
