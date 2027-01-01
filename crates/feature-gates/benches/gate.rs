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
use feature_gates::{FeatureSet, Mask};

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
                let mut builder = Big::builder();
                builder.try_parse(black_box(raw)).expect("valid input");
                black_box(builder.build())
            });
        });
    }
    group.finish();
}

fn bench_parse_error(c: &mut Criterion) {
    c.bench_function("try_parse/unknown_feature", |b| {
        b.iter(|| {
            let mut builder = Big::builder();
            black_box(builder.try_parse(black_box("Nope=true")).is_err())
        });
    });
}

fn bench_query(c: &mut Criterion) {
    let mut builder = Big::builder();
    builder.try_parse(&raw_pairs(64)).expect("valid input");
    let gate = builder.build();
    let mask = Mask::<Big>::of(Big::F00) | Mask::of(Big::F01) | Mask::of(Big::F62);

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

    // 少量 Feature 的 set：按名查询走线性扫描（`LINEAR_SCAN_MAX` 之下）
    let small = Small::builder().build();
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
