//! 公开 API 的行为测试：声明（`#[derive(FeatureSet)]`）、解析、查询、边界。
//!
//! 作为独立 crate 编译，所以 derive 展开出的 `::feature_gates::…` 路径能解析；
//! 只走公开接口，不碰私有实现。

use feature_gates::{Error, FeatureGate, FeatureSet, Mask, Stage, hash_name};

/// 四种阶段各一个，外加两个偏离阶段默认的变体；超过 `LINEAR_SCAN_MAX`，按名查询走哈希索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq, FeatureSet)]
enum TestFeatures {
    /// Alpha，默认关。
    #[stage(Alpha)]
    A,
    /// Beta，默认开；进入 Beta 的版本。
    #[stage(Beta, since = "0.3.0")]
    B,
    /// GA：恒为开。
    #[stage(GA)]
    C,
    /// 已移除，锁定为 false。
    #[stage(Deprecated, default = false)]
    D,
    /// Beta 但显式默认关：偏离阶段默认。
    #[stage(Beta, default = false)]
    E,
    /// Alpha 但显式默认开：偏离阶段默认。
    #[stage(Alpha, default = true)]
    F,
    /// 名字较长，覆盖哈希索引与 Debug 输出。
    #[stage(Beta)]
    TxnModeWriteWithSharedBuffer,
}

/// 一个 GA Feature：边界 1。
#[derive(Debug, Clone, Copy, PartialEq, Eq, FeatureSet)]
enum Tiny {
    /// 唯一的特性。
    #[stage(GA)]
    Only,
}

/// 空集：边界 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq, FeatureSet)]
enum Empty {}

#[test]
fn stage_decides_default_and_lock() {
    assert_eq!(TestFeatures::ALL.len(), 7);
    for (i, f) in TestFeatures::ALL.iter().enumerate() {
        assert_eq!(f.mask(), 1u64 << i, "{}", f.name());
    }
    assert_eq!(TestFeatures::A.name(), "A");
    assert_eq!(
        TestFeatures::TxnModeWriteWithSharedBuffer.name(),
        "TxnModeWriteWithSharedBuffer"
    );
    assert_eq!(TestFeatures::A.stage(), Stage::Alpha);
    assert_eq!(TestFeatures::C.stage(), Stage::GA);
    assert_eq!(TestFeatures::A.since(), None);
    assert_eq!(TestFeatures::B.since(), Some("0.3.0"));
    // 省略默认值：取阶段的默认
    assert!(!TestFeatures::A.default());
    assert!(TestFeatures::B.default());
    assert!(TestFeatures::C.default());
    assert!(!TestFeatures::D.default());
    // 显式默认值：Alpha / Beta 可偏离
    assert!(!TestFeatures::E.default());
    assert!(TestFeatures::F.default());
}

#[test]
fn meta_rows_match_enum() {
    assert_eq!(TestFeatures::META.len(), TestFeatures::ALL.len());
    for (row, f) in TestFeatures::META.iter().zip(TestFeatures::ALL) {
        assert_eq!(row.name, f.name());
        assert_eq!(row.mask, f.mask());
        assert_eq!(row.default, f.default());
        assert_eq!(row.stage, f.stage());
        assert_eq!(
            row.lock_to_default,
            matches!(f.stage(), Stage::GA | Stage::Deprecated),
            "{}",
            f.name()
        );
    }
}

#[test]
fn grammar_empty_input_is_noop() {
    for raw in ["", " ", ",", ",,,", " , , "] {
        let mut b = TestFeatures::builder();
        b.try_parse(raw)
            .unwrap_or_else(|e| panic!("{raw:?} 应当是 no-op，实际: {e}"));
        let gate = b.build();
        assert!(!gate.is_enabled(TestFeatures::A), "{raw:?}");
        assert!(gate.is_enabled(TestFeatures::B), "{raw:?}");
    }
}

#[test]
fn grammar_whitespace_and_last_write_wins() {
    let mut b = TestFeatures::builder();
    b.try_parse("  A = true , B=false , A=false  ").unwrap();
    let gate = b.build();
    assert!(!gate.is_enabled(TestFeatures::A));
    assert!(!gate.is_enabled(TestFeatures::B));
}

#[test]
fn grammar_error_table() {
    type Pred = fn(&Error) -> bool;
    let cases: &[(&str, Pred)] = &[
        (
            "A",
            |e| matches!(e, Error::InvalidFormat { raw, reason, .. } if raw == "A" && *reason == "missing '='"),
        ),
        (
            "  A  ",
            |e| matches!(e, Error::InvalidFormat { raw, reason, .. } if raw == "A" && *reason == "missing '='"),
        ),
        (
            "=true",
            |e| matches!(e, Error::InvalidFormat { raw, reason, .. } if *reason == "missing feature name"),
        ),
        (
            "A=1",
            |e| matches!(e, Error::InvalidFormat { reason, .. } if *reason == "value must be true or false"),
        ),
        (
            "A=TRUE",
            |e| matches!(e, Error::InvalidFormat { reason, .. } if *reason == "value must be true or false"),
        ),
        (
            "A=true=1",
            |e| matches!(e, Error::InvalidFormat { reason, .. } if *reason == "value must be true or false"),
        ),
        (
            "Nope=true",
            |e| matches!(e, Error::UnknownFeature { name, known, .. } if name == "Nope" && known.len() == 7),
        ),
        ("C=false", |e| {
            matches!(e, Error::LockedFeature { name, default, requested, .. }
                    if *name == "C" && *default && !*requested)
        }),
        ("D=true", |e| {
            matches!(e, Error::LockedFeature { name, default, requested, .. }
                    if *name == "D" && !*default && *requested)
        }),
    ];
    for (raw, pred) in cases {
        let err = TestFeatures::builder().try_parse(raw).expect_err(raw);
        assert!(pred(&err), "{raw:?} -> {err:?}");
    }
}

#[test]
fn layout_is_u64() {
    assert_eq!(std::mem::size_of::<FeatureGate<TestFeatures>>(), 8);
    assert_eq!(std::mem::align_of::<FeatureGate<TestFeatures>>(), 8);
}

#[test]
fn feature_gate_is_send_sync_static_copy() {
    fn assert_traits<T: Send + Sync + 'static + Copy + Clone>() {}
    fn assert_auto_traits<T: Send + Sync + 'static>() {}
    assert_traits::<FeatureGate<TestFeatures>>();
    assert_auto_traits::<feature_gates::FeatureGateBuilder<TestFeatures>>();
}

#[test]
fn defaults() {
    let gate = TestFeatures::builder().build();
    assert!(!gate.is_enabled(TestFeatures::A));
    assert!(gate.is_enabled(TestFeatures::B));
    assert!(gate.is_enabled(TestFeatures::C));
    assert!(!gate.is_enabled(TestFeatures::D));
    assert!(!gate.is_enabled(TestFeatures::E));
    assert!(gate.is_enabled(TestFeatures::F));
    assert!(gate.is_enabled(TestFeatures::TxnModeWriteWithSharedBuffer));
}

#[test]
fn parse_basic() {
    let gate = FeatureGate::<TestFeatures>::parse("A=true,B=false").unwrap();
    assert!(gate.is_enabled(TestFeatures::A));
    assert!(!gate.is_enabled(TestFeatures::B));
}

#[test]
fn feature_gate_parse_direct() {
    let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
    assert!(gate.is_enabled(TestFeatures::A));
}

#[test]
fn layers_compose_last_write_wins() {
    // 多层来源：后一层覆盖前一层，同一层内最后一对生效
    let mut b = TestFeatures::builder();
    b.try_parse("A=true,B=true").unwrap();
    b.try_parse("A=false,B=true,A=true").unwrap();
    let gate = b.build();
    assert!(gate.is_enabled(TestFeatures::A));
    assert!(gate.is_enabled(TestFeatures::B));
}

#[test]
fn parse_atomic_on_error() {
    let mut b = TestFeatures::builder();
    assert!(b.try_parse("B=false,Nope=true").is_err());
    assert!(b.build().is_enabled(TestFeatures::B));
}

#[test]
fn parse_locked_rejected() {
    // 等于默认值的写法是 no-op，改成非默认值才报错
    assert!(FeatureGate::<TestFeatures>::parse("C=false").is_err());
    assert!(FeatureGate::<TestFeatures>::parse("C=true").is_ok());
    assert!(FeatureGate::<TestFeatures>::parse("D=true").is_err());
    assert!(FeatureGate::<TestFeatures>::parse("D=false").is_ok());
}

#[test]
fn copy_semantics() {
    let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
    let gate2 = gate;
    assert!(gate.is_enabled(TestFeatures::A));
    assert!(gate2.is_enabled(TestFeatures::A));
}

#[test]
fn batch_query_api() {
    let mut b = TestFeatures::builder();
    b.try_parse("A=true,B=false").unwrap();
    let gate = b.build();
    type M = Mask<TestFeatures>;
    let ab = M::of(TestFeatures::A) | M::of(TestFeatures::B);
    assert!(gate.any_enabled(ab));
    assert!(!gate.all_enabled(ab));
    assert!(gate.all_enabled(M::of(TestFeatures::A)));
    assert!(!gate.any_enabled(M::NONE));
    assert!(gate.all_enabled(M::NONE));
    assert_eq!(M::of(TestFeatures::A).bits(), TestFeatures::A.mask());
    let union = TestFeatures::META.iter().fold(0u64, |acc, m| acc | m.mask);
    assert_eq!(M::ALL.bits(), union);
}

#[test]
fn from_bits_normalizes_locked_bits() {
    // 锁定项 C(true) / D(false)：无论输入位如何，构造后都等于默认值。
    let (c, d) = (TestFeatures::C.mask(), TestFeatures::D.mask());
    let inputs = [0u64, u64::MAX, 0b1010, u64::MAX ^ (c | d)];
    for raw in inputs {
        let gate = FeatureGate::<TestFeatures>::from_bits(raw);
        assert!(gate.is_enabled(TestFeatures::C), "{raw:#b}");
        assert!(!gate.is_enabled(TestFeatures::D), "{raw:#b}");
        assert_eq!(
            gate.bits(),
            (raw & !TestFeatures::LOCKED_MASK) | TestFeatures::LOCKED_ON_BITS
        );
        assert_eq!(
            FeatureGate::<TestFeatures>::from_bits(gate.bits()).bits(),
            gate.bits(),
            "幂等"
        );
    }
    // set 之外的位原样保留，且没有任何查询会读到它们。
    let gate = FeatureGate::<TestFeatures>::from_bits(1 << 63);
    assert!(gate.bits() & (1 << 63) != 0);
    let unlocked = Mask::<TestFeatures>::of(TestFeatures::A)
        | Mask::of(TestFeatures::B)
        | Mask::of(TestFeatures::E);
    assert!(!gate.any_enabled(unlocked));
    assert_eq!(
        gate.known_features().filter(|(_, on)| *on).count(),
        1,
        "from_bits 只归一化锁定位：仅锁定项 C 开启"
    );
}

#[test]
fn every_query_path_agrees() {
    // 不变量：所有查询都是对存储位的位测试，所以对任意输入、每个 Feature，
    // 名字路径、变体路径、遍历路径、批量路径与锁定规则全部一致。
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..256 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let gate = FeatureGate::<TestFeatures>::from_bits(seed);
        for (f, current) in gate.known_features() {
            let name = f.name();
            assert_eq!(gate.is_enabled_named(name), Some(current), "{name}");
            assert_eq!(gate.is_enabled(f), current, "{name}");
            let single = Mask::<TestFeatures>::of(f);
            assert_eq!(gate.any_enabled(single), current, "{name}");
            assert_eq!(gate.all_enabled(single), current, "{name}");
            if matches!(f.stage(), Stage::GA | Stage::Deprecated) {
                assert_eq!(current, f.default(), "{name}");
            }
        }
    }
    let all_on = FeatureGate::<TestFeatures>::from_bits(u64::MAX);
    assert!(all_on.is_enabled(TestFeatures::A) && all_on.is_enabled(TestFeatures::B));
    assert!(all_on.is_enabled(TestFeatures::C) && !all_on.is_enabled(TestFeatures::D));
    assert!(all_on.is_enabled(TestFeatures::TxnModeWriteWithSharedBuffer));
}

#[test]
fn const_constructors() {
    const GATE: FeatureGate<TestFeatures> = FeatureGate::<TestFeatures>::DEFAULT;
    const FROM_ZERO: FeatureGate<TestFeatures> = FeatureGate::<TestFeatures>::from_bits(0);
    const ZERO_BITS: u64 = FROM_ZERO.bits();
    const ANY_ALL: bool = FROM_ZERO.any_enabled(Mask::<TestFeatures>::ALL);
    const C_DEFAULT: bool = GATE.bits() & TestFeatures::META[2].mask != 0;
    assert_eq!(
        std::hint::black_box(ZERO_BITS),
        TestFeatures::LOCKED_ON_BITS
    );
    assert!(std::hint::black_box(ANY_ALL));
    assert!(
        std::hint::black_box(C_DEFAULT),
        "锁定位在 const 构造时也被归一化"
    );
}

#[test]
fn name_index_resolves_every_feature() {
    for m in TestFeatures::META {
        let hit = TestFeatures::lookup(m.name).unwrap_or_else(|| panic!("{}", m.name));
        assert!(std::ptr::eq(hit, m), "{}", m.name);
    }
    for unknown in ["", "a", "A ", "TxnModeWriteWithSharedBufferX", "Nope"] {
        assert!(TestFeatures::lookup(unknown).is_none(), "{unknown:?}");
    }
    // 哈希质量：64 个只差尾部的名字，首页冲突总量必须有界。
    let mask = feature_gates::index_slot_count(64) - 1;
    let mut homes: Vec<usize> = (0..64)
        .map(|i| (hash_name(format!("F{i:02}").as_bytes()) as usize) & mask)
        .collect();
    homes.sort_unstable();
    homes.dedup();
    let distinct = homes.len();
    // 均匀哈希的期望值：256 · (1 − (255/256)^64) ≈ 56.6；留 4 的余量。
    assert!(distinct >= 52, "64 个名字只落到 {distinct} 个首页槽");
}

#[test]
fn edge_one_feature() {
    assert_eq!(Tiny::ALL.len(), 1);
    assert!(Tiny::builder().build().is_enabled(Tiny::Only));
    let mut b = Tiny::builder();
    b.try_parse("Only=true").unwrap();
    assert!(b.try_parse("Only=false").is_err());
    assert_eq!(Tiny::lookup("Only").unwrap().name, "Only");
    assert!(Tiny::lookup("Nope").is_none());
    assert_eq!(Mask::<Tiny>::ALL.bits(), Tiny::Only.mask());
    assert_eq!(feature_gates::index_slot_count(Tiny::META.len()), 8);
}

#[test]
fn edge_zero_features() {
    assert!(Empty::ALL.is_empty());
    assert!(Empty::META.is_empty());
    assert_eq!(<Empty as FeatureSet>::DEFAULT_BITS, 0);
    let gate: FeatureGate<Empty> = FeatureGate::DEFAULT;
    assert_eq!(gate.bits(), 0);
    assert_eq!(gate.known_features().count(), 0);
    assert_eq!(gate.is_enabled_named("Only"), None);
    assert!(!gate.any_enabled(Mask::ALL));
    assert!(gate.all_enabled(Mask::ALL));
    assert!(gate.all_enabled(Mask::NONE));
    let mut b = Empty::builder();
    b.try_parse("A=true").unwrap_err();
    b.try_parse("").unwrap();
    assert_eq!(format!("{gate:?}"), "FeatureGate {  }");
}

#[test]
fn is_enabled_named() {
    let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
    assert_eq!(gate.is_enabled_named("A"), Some(true));
    assert_eq!(gate.is_enabled_named("C"), Some(true));
    assert_eq!(gate.is_enabled_named("Nope"), None);
}

#[test]
fn known_features_lists_every_variant() {
    let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
    let seen: Vec<_> = gate.known_features().collect();
    assert_eq!(seen.len(), 7);
    assert_eq!(seen[0], (TestFeatures::A, true));
    assert_eq!(seen[2], (TestFeatures::C, true));
    assert_eq!(seen[3], (TestFeatures::D, false));
    assert_eq!(seen[6], (TestFeatures::TxnModeWriteWithSharedBuffer, true));
}

#[test]
fn debug_readable() {
    let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
    let s = format!("{gate:?}");
    assert!(s.contains("A: true"));
    assert!(s.contains("C: true"));
}

#[test]
fn default_impl() {
    let gate: FeatureGate<TestFeatures> = Default::default();
    assert!(!gate.is_enabled(TestFeatures::A));
    assert!(gate.is_enabled(TestFeatures::B));
}

#[test]
fn error_display_lists_known_and_lock() {
    let err = FeatureGate::<TestFeatures>::parse("Nope=true").unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("unknown feature: Nope"));
    assert!(msg.contains("TxnModeWriteWithSharedBuffer"));

    let err = FeatureGate::<TestFeatures>::parse("C=false").unwrap_err();
    assert!(err.to_string().contains("is locked to its default true"));

    let err = FeatureGate::<TestFeatures>::parse("A=1").unwrap_err();
    assert_eq!(
        err.to_string(),
        "invalid format: A=1 (value must be true or false)"
    );
}
