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

/// 70 个 Feature：位集跨到第二个 `u64` 字，最后一个锁定为开。
macro_rules! wide {
    ($($f:ident),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, FeatureSet)]
        enum Wide {
            $(#[stage(Alpha)] $f,)*
            #[stage(GA)]
            Locked,
        }
    };
}
wide!(
    F00, F01, F02, F03, F04, F05, F06, F07, F08, F09, F10, F11, F12, F13, F14, F15, F16, F17, F18,
    F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35, F36, F37,
    F38, F39, F40, F41, F42, F43, F44, F45, F46, F47, F48, F49, F50, F51, F52, F53, F54, F55, F56,
    F57, F58, F59, F60, F61, F62, F63, F64, F65, F66, F67, F68,
);

/// 129 个 Feature：三个字，最后一个（下标 128）锁定为关。
macro_rules! wider {
    ($($f:ident),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, FeatureSet)]
        enum Wider {
            $(#[stage(Alpha)] $f,)*
            #[stage(Deprecated, default = false)]
            LockedOff,
        }
    };
}
wider!(
    F00, F01, F02, F03, F04, F05, F06, F07, F08, F09, F10, F11, F12, F13, F14, F15, F16, F17, F18,
    F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35, F36, F37,
    F38, F39, F40, F41, F42, F43, F44, F45, F46, F47, F48, F49, F50, F51, F52, F53, F54, F55, F56,
    F57, F58, F59, F60, F61, F62, F63, F64, F65, F66, F67, F68, F69, F70, F71, F72, F73, F74, F75,
    F76, F77, F78, F79, F80, F81, F82, F83, F84, F85, F86, F87, F88, F89, F90, F91, F92, F93, F94,
    F95, F96, F97, F98, F99, F100, F101, F102, F103, F104, F105, F106, F107, F108, F109, F110,
    F111, F112, F113, F114, F115, F116, F117, F118, F119, F120, F121, F122, F123, F124, F125, F126,
    F127,
);

fn parse(raw: &str) -> Result<FeatureGate<TestFeatures>, Error> {
    raw.parse()
}

#[test]
fn stage_decides_default_and_lock() {
    assert_eq!(TestFeatures::ALL.len(), 7);
    for (i, f) in TestFeatures::ALL.iter().enumerate() {
        assert_eq!(f.bit(), bit(i), "{}", f.name());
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
    assert!(!TestFeatures::A.enabled_by_default());
    assert!(TestFeatures::B.enabled_by_default());
    assert!(TestFeatures::C.enabled_by_default());
    assert!(!TestFeatures::D.enabled_by_default());
    // 显式默认值：Alpha / Beta 可偏离
    assert!(!TestFeatures::E.enabled_by_default());
    assert!(TestFeatures::F.enabled_by_default());
}

/// 第 `i` 个 Feature 应得的位：与 derive 无关的独立算法。
fn bit(i: usize) -> feature_gates::Bit {
    feature_gates::Bit {
        word: (i / 64) as u8,
        mask: 1 << (i % 64),
    }
}

#[test]
fn meta_rows_match_enum() {
    assert_eq!(TestFeatures::META.len(), TestFeatures::ALL.len());
    for (row, f) in TestFeatures::META.iter().zip(TestFeatures::ALL) {
        assert_eq!(row.name, f.name());
        assert_eq!((row.word, row.mask), (f.bit().word, f.bit().mask));
        assert_eq!(row.default, f.enabled_by_default());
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
        let gate = parse(raw).unwrap_or_else(|e| panic!("{raw:?} should be a no-op, got: {e}"));
        assert!(!gate.is_enabled(TestFeatures::A), "{raw:?}");
        assert!(gate.is_enabled(TestFeatures::B), "{raw:?}");
    }
}

#[test]
fn grammar_whitespace_and_last_write_wins() {
    let gate = parse("  A = true , B=false , A=false  ").unwrap();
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
        let err = parse(raw).expect_err(raw);
        assert!(pred(&err), "{raw:?} -> {err:?}");
    }
}

#[test]
fn layout_follows_bitset_width() {
    assert_eq!(std::mem::size_of::<FeatureGate<TestFeatures>>(), 8);
    assert_eq!(std::mem::align_of::<FeatureGate<TestFeatures>>(), 8);
    // 70 个 Feature：两个 u64 字。
    assert_eq!(std::mem::size_of::<FeatureGate<Wide>>(), 16);
    assert_eq!(std::mem::size_of::<Mask<Wide>>(), 16);
}

#[test]
fn feature_gate_is_send_sync_static_copy() {
    fn assert_traits<T: Send + Sync + 'static + Copy + Clone + std::fmt::Debug>() {}
    assert_traits::<FeatureGate<TestFeatures>>();
    assert_traits::<FeatureGate<Wide>>();
}

#[test]
fn defaults() {
    let gate = FeatureGate::<TestFeatures>::DEFAULT;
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
    let gate = parse("A=true,B=false").unwrap();
    assert!(gate.is_enabled(TestFeatures::A));
    assert!(!gate.is_enabled(TestFeatures::B));
}

#[test]
fn layers_compose_last_write_wins() {
    // 多层来源：后一层覆盖前一层，同一层内最后一对生效
    let gate = FeatureGate::<TestFeatures>::DEFAULT
        .with_overrides("A=true,B=true")
        .unwrap()
        .with_overrides("A=false,B=true,A=true")
        .unwrap();
    assert!(gate.is_enabled(TestFeatures::A));
    assert!(gate.is_enabled(TestFeatures::B));
}

#[test]
fn parse_atomic_on_error() {
    // with_overrides 按值接收：失败时原 gate 不变。
    let base = parse("A=true").unwrap();
    assert!(base.with_overrides("B=false,Nope=true").is_err());
    assert!(base.is_enabled(TestFeatures::A));
    assert!(base.is_enabled(TestFeatures::B));
}

#[test]
fn parse_locked_rejected() {
    // 等于默认值的写法是 no-op，改成非默认值才报错
    assert!(parse("C=false").is_err());
    assert!(parse("C=true").is_ok());
    assert!(parse("D=true").is_err());
    assert!(parse("D=false").is_ok());
}

#[test]
fn copy_semantics() {
    let gate = parse("A=true").unwrap();
    let gate2 = gate;
    assert!(gate.is_enabled(TestFeatures::A));
    assert!(gate2.is_enabled(TestFeatures::A));
}

#[test]
fn batch_query_api() {
    let gate = parse("A=true,B=false").unwrap();
    type M = Mask<TestFeatures>;
    let ab = M::of(TestFeatures::A) | M::of(TestFeatures::B);
    assert!(gate.any_enabled(ab));
    assert!(!gate.all_enabled(ab));
    assert!(gate.all_enabled(M::of(TestFeatures::A)));
    assert!(!gate.any_enabled(M::NONE));
    assert!(gate.all_enabled(M::NONE));
    assert!(gate.all_enabled(M::of(TestFeatures::A) | M::of(TestFeatures::C)));
    assert!(!gate.all_enabled(M::of(TestFeatures::B) | M::of(TestFeatures::C)));
    assert!(gate.all_enabled(M::of(TestFeatures::A) | M::NONE));
}

#[test]
fn from_bits_normalizes_locked_bits() {
    // 锁定项 C(true) / D(false)：无论输入位如何，构造后都等于默认值。
    let inputs = [0u64, u64::MAX, 0b1010, u64::MAX ^ (1 << 2 | 1 << 3)];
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
            gate.bits()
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
        "from_bits only normalizes locked bits: just C"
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
                assert_eq!(current, f.enabled_by_default(), "{name}");
            }
        }
    }
    let all_on = FeatureGate::<TestFeatures>::from_bits(u64::MAX);
    assert!(all_on.is_enabled(TestFeatures::A) && all_on.is_enabled(TestFeatures::B));
    assert!(all_on.is_enabled(TestFeatures::C) && !all_on.is_enabled(TestFeatures::D));
    assert!(all_on.is_enabled(TestFeatures::TxnModeWriteWithSharedBuffer));
}

#[test]
fn const_default() {
    const GATE: FeatureGate<TestFeatures> = FeatureGate::<TestFeatures>::DEFAULT;
    assert!(GATE.is_enabled(TestFeatures::C));
}

#[test]
fn wide_set_spans_words() {
    assert_eq!(Wide::ALL.len(), 70);
    // 第 69 个（下标 69）是 GA：在第二个字里，锁定为开。
    let gate: FeatureGate<Wide> = "F00=true,F64=true,F68=true".parse().unwrap();
    assert!(gate.is_enabled(Wide::F00));
    assert!(gate.is_enabled(Wide::F64));
    assert!(gate.is_enabled(Wide::F68));
    assert!(!gate.is_enabled(Wide::F01));
    assert!(!gate.is_enabled(Wide::F63));
    assert!(gate.is_enabled(Wide::Locked));
    assert_eq!(gate.is_enabled_named("F69"), None);
    assert_eq!(gate.is_enabled_named("Locked"), Some(true));
    assert!("Locked=false".parse::<FeatureGate<Wide>>().is_err());
    assert!("Locked=true".parse::<FeatureGate<Wide>>().is_ok());
    assert!(Wide::Locked.enabled_by_default());
    assert_eq!(Wide::Locked.stage(), Stage::GA);
    // 129 个变体的 set：三个字。
    assert_eq!(<Wider as FeatureSet>::ALL.len(), 129);
    let wider = FeatureGate::<Wider>::DEFAULT
        .with_overrides("F127=true,F64=true,F00=true")
        .unwrap();
    assert!(wider.is_enabled(Wider::F127) && wider.is_enabled(Wider::F64));
    assert!(wider.is_enabled(Wider::F00));
    assert!(!wider.is_enabled(Wider::F01));
    assert!(!wider.is_enabled(Wider::F126));
    assert_eq!(wider.is_enabled_named("F127"), Some(true));
    assert_eq!(wider.known_features().filter(|(_, on)| *on).count(), 3);
    assert!(!wider.is_enabled(Wider::LockedOff));
    assert!("LockedOff=true".parse::<FeatureGate<Wider>>().is_err());
    assert!(!Wider::LockedOff.enabled_by_default());
    // 掩码跨字也能合并。
    let mask = Mask::of(Wide::F00) | Mask::of(Wide::Locked);
    assert!(gate.any_enabled(mask));
    assert!(gate.all_enabled(mask));
    assert!(!gate.all_enabled(Mask::of(Wide::F01) | Mask::of(Wide::Locked)));
    assert_eq!(gate.known_features().count(), 70);
    assert_eq!(format!("{gate:?}").matches(": true").count(), 4);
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
    for m in Wide::META {
        assert!(std::ptr::eq(Wide::lookup(m.name).unwrap(), m), "{}", m.name);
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
    assert!(
        distinct >= 52,
        "64 names landed on only {distinct} home slots"
    );
}

#[test]
fn edge_one_feature() {
    assert_eq!(Tiny::ALL.len(), 1);
    assert!(FeatureGate::<Tiny>::DEFAULT.is_enabled(Tiny::Only));
    assert!("Only=true".parse::<FeatureGate<Tiny>>().is_ok());
    assert!("Only=false".parse::<FeatureGate<Tiny>>().is_err());
    assert_eq!(Tiny::lookup("Only").unwrap().name, "Only");
    assert!(Tiny::lookup("Nope").is_none());
    assert_eq!(Mask::<Tiny>::NONE.bits(), 0);
    assert_eq!(feature_gates::index_slot_count(Tiny::META.len()), 8);
}

#[test]
fn edge_zero_features() {
    assert!(Empty::ALL.is_empty());
    assert!(Empty::META.is_empty());
    let gate: FeatureGate<Empty> = FeatureGate::DEFAULT;
    assert_eq!(gate.bits(), 0);
    assert_eq!(gate.known_features().count(), 0);
    assert_eq!(gate.is_enabled_named("Only"), None);
    assert!(!gate.any_enabled(Mask::NONE));
    assert!(gate.all_enabled(Mask::NONE));
    assert!("A=true".parse::<FeatureGate<Empty>>().is_err());
    assert!("".parse::<FeatureGate<Empty>>().is_ok());
    assert_eq!(format!("{gate:?}"), "FeatureGate {  }");
}

#[test]
fn is_enabled_named() {
    let gate = parse("A=true").unwrap();
    assert_eq!(gate.is_enabled_named("A"), Some(true));
    assert_eq!(gate.is_enabled_named("C"), Some(true));
    assert_eq!(gate.is_enabled_named("Nope"), None);
}

#[test]
fn known_features_lists_every_variant() {
    let gate = parse("A=true").unwrap();
    let seen: Vec<_> = gate.known_features().collect();
    assert_eq!(seen.len(), 7);
    assert_eq!(seen[0], (TestFeatures::A, true));
    assert_eq!(seen[2], (TestFeatures::C, true));
    assert_eq!(seen[3], (TestFeatures::D, false));
    assert_eq!(seen[6], (TestFeatures::TxnModeWriteWithSharedBuffer, true));
}

#[test]
fn debug_readable() {
    let gate = parse("A=true").unwrap();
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
    let err = parse("Nope=true").unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("unknown feature: Nope"));
    assert!(msg.contains("TxnModeWriteWithSharedBuffer"));

    let err = parse("C=false").unwrap_err();
    assert!(err.to_string().contains("is locked to its default true"));

    let err = parse("A=1").unwrap_err();
    assert_eq!(
        err.to_string(),
        "invalid format: A=1 (value must be true or false)"
    );
}
