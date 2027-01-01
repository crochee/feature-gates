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
use feature_gates::{Mask, feature_set};

feature_set! {
    pub struct Big;

    F00 => (Alpha, false), F01 => (Beta, true), F02 => (Alpha, false), F03 => (Alpha, false),
    F04 => (Alpha, false), F05 => (Beta, true), F06 => (Alpha, false), F07 => (Alpha, false),
    F08 => (Alpha, false), F09 => (Beta, true), F10 => (Alpha, false), F11 => (Alpha, false),
    F12 => (Alpha, false), F13 => (Beta, true), F14 => (Alpha, false), F15 => (Alpha, false),
    F16 => (Alpha, false), F17 => (Beta, true), F18 => (Alpha, false), F19 => (Alpha, false),
    F20 => (Alpha, false), F21 => (Beta, true), F22 => (Alpha, false), F23 => (Alpha, false),
    F24 => (Alpha, false), F25 => (Beta, true), F26 => (Alpha, false), F27 => (Alpha, false),
    F28 => (Alpha, false), F29 => (Beta, true), F30 => (Alpha, false), F31 => (Alpha, false),
    F32 => (Alpha, false), F33 => (Beta, true), F34 => (Alpha, false), F35 => (Alpha, false),
    F36 => (Alpha, false), F37 => (Beta, true), F38 => (Alpha, false), F39 => (Alpha, false),
    F40 => (Alpha, false), F41 => (Beta, true), F42 => (Alpha, false), F43 => (Alpha, false),
    F44 => (Alpha, false), F45 => (Beta, true), F46 => (Alpha, false), F47 => (Alpha, false),
    F48 => (Alpha, false), F49 => (Beta, true), F50 => (Alpha, false), F51 => (Alpha, false),
    F52 => (Alpha, false), F53 => (Beta, true), F54 => (Alpha, false), F55 => (Alpha, false),
    F56 => (Alpha, false), F57 => (Beta, true), F58 => (Alpha, false), F59 => (Alpha, false),
    F60 => (Alpha, false), F61 => (Beta, true), F62 => (Alpha, false), F63 => (Alpha, false),
}

feature_set! {
    pub struct Small;

    Alpha => (Alpha, false),
    Beta => (Beta, true),
    GA => (GA),
    Dep => (Deprecated, false),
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
    let mask = Mask::<Big>::of::<F00>() | Mask::of::<F01>() | Mask::of::<F62>();

    c.bench_function("query/is_enabled", |b| {
        b.iter(|| black_box(gate.is_enabled::<F00>()));
    });
    c.bench_function("query/accessor", |b| b.iter(|| black_box(gate.f63())));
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
