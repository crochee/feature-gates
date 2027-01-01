// README 即 crate 文档：rustdoc 把它当作根页渲染，其中的 Rust 代码块都是 doctest，
// 与 `cargo test --doc` 一起跑，文档不可能和接口漂移。
#![doc = include_str!("../../../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fmt;
use std::marker::PhantomData;

#[doc(inline)]
pub use feature_gates_derive::FeatureSet;

// ==================== 公共类型 ====================

/// Feature 的生命周期阶段（对齐 etcd / Kubernetes 的 `alpha/beta/ga/deprecated`）。
///
/// 生命周期：Alpha → Beta → GA（锁定）→ 从 set 中删除。删除后名字成为未知 Feature，
/// 解析报 [`Error::UnknownFeature`]，与 etcd / Kubernetes 移除 gate 后的行为一致。
///
/// 阶段决定默认值与锁定，由 [`FeatureSet`] derive 在展开时落实：`Alpha` 默认关、`Beta` 默认开、
/// `GA` 恒为开启且锁定——不写默认值就取这里的值；`Deprecated` 自动锁定，`default` 必须声明
/// （已 GA 的为 `true`，已移除的为 `false`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// 实验特性，默认关闭，可自由开关。
    Alpha,
    /// 预发布特性，默认开启，可自由开关。
    Beta,
    /// 正式特性：恒为开启、不可关闭——自动锁定。
    GA,
    /// 已废弃：开关不再使用、只为兼容保留名字——自动锁定；`default` 必须声明
    /// （已 GA 的为 `true`，已移除的为 `false`）。
    Deprecated,
}

/// 密封标记：只有 `#[derive(FeatureSet)]` 能实现 [`FeatureSet`]，因此展开出的每条不变量
/// （数量 ≤ 256、名字与 `META` 一致、位序号即声明顺序）对全部实现成立。
#[doc(hidden)]
pub mod __sealed {
    /// 密封 trait；下游不应也无法实现。
    pub trait Sealed {}
}

/// 位集中的一个位：`word` 是 `u64` 字的下标，`mask` 是字内掩码。
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bit {
    /// `u64` 字下标（`声明顺序 / 64`）。`u8`：最多 256 个 Feature，行大小与无此字段时相同（32 字节）。
    pub word: u8,
    /// 字内掩码（`1 << 声明顺序 % 64`）。
    pub mask: u64,
}

/// 位集：derive 按变体数选宽度（≤ 64 为 `u64`，否则 `[u64; N]`），库对它泛型。
/// `u64` 情形单态化后 `word` 恒为 0，折叠成与手写位运算相同的指令。库内部使用。
#[doc(hidden)]
pub trait Bits: Copy + Eq + fmt::Debug {
    /// 全零。
    const ZERO: Self;
    /// `bit` 是否置位。
    fn get(self, bit: Bit) -> bool;
    /// 置位。
    fn set(&mut self, bit: Bit);
    /// 清位。
    fn clear(&mut self, bit: Bit);
    /// `(self & !touched) | set`：`touched` 标出的位换成 `set` 的对应位，其余保留。
    fn overlay(self, touched: Self, set: Self) -> Self;
    /// 并集。
    fn or(self, rhs: Self) -> Self;
    /// 与 `rhs` 有公共位。
    fn intersects(self, rhs: Self) -> bool;
    /// 包含 `rhs` 的全部位。
    fn contains(self, rhs: Self) -> bool;
    /// 只含 `bit`。
    fn from_bit(bit: Bit) -> Self;
}

impl Bits for u64 {
    const ZERO: Self = 0;
    #[inline(always)]
    fn get(self, bit: Bit) -> bool {
        self & bit.mask != 0
    }
    #[inline(always)]
    fn set(&mut self, bit: Bit) {
        *self |= bit.mask;
    }
    #[inline(always)]
    fn clear(&mut self, bit: Bit) {
        *self &= !bit.mask;
    }
    #[inline(always)]
    fn overlay(self, touched: Self, set: Self) -> Self {
        (self & !touched) | set
    }
    #[inline(always)]
    fn or(self, rhs: Self) -> Self {
        self | rhs
    }
    #[inline(always)]
    fn intersects(self, rhs: Self) -> bool {
        self & rhs != 0
    }
    #[inline(always)]
    fn contains(self, rhs: Self) -> bool {
        self & rhs == rhs
    }
    #[inline(always)]
    fn from_bit(bit: Bit) -> Self {
        bit.mask
    }
}

impl<const N: usize> Bits for [u64; N] {
    const ZERO: Self = [0; N];
    #[inline(always)]
    fn get(self, bit: Bit) -> bool {
        self[bit.word as usize] & bit.mask != 0
    }
    #[inline(always)]
    fn set(&mut self, bit: Bit) {
        self[bit.word as usize] |= bit.mask;
    }
    #[inline(always)]
    fn clear(&mut self, bit: Bit) {
        self[bit.word as usize] &= !bit.mask;
    }
    #[inline(always)]
    fn overlay(self, touched: Self, set: Self) -> Self {
        std::array::from_fn(|i| (self[i] & !touched[i]) | set[i])
    }
    #[inline(always)]
    fn or(self, rhs: Self) -> Self {
        std::array::from_fn(|i| self[i] | rhs[i])
    }
    #[inline(always)]
    fn intersects(self, rhs: Self) -> bool {
        self.iter().zip(rhs).any(|(a, b)| a & b != 0)
    }
    #[inline(always)]
    fn contains(self, rhs: Self) -> bool {
        self.iter().zip(rhs).all(|(a, b)| a & b == b)
    }
    #[inline(always)]
    fn from_bit(bit: Bit) -> Self {
        let mut bits = Self::ZERO;
        bits[bit.word as usize] = bit.mask;
        bits
    }
}

/// derive 生成的元数据行：库内部按它解析与查询，不是公开 API。
///
/// 不是 `#[non_exhaustive]`：derive 在另一个 crate 里以结构体字面量构造它。
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Meta {
    /// Feature 名，即 `--feature-gates` 中使用的变体名。
    pub name: &'static str,
    /// `u64` 字下标（`声明顺序 / 64`）。`u8`：最多 256 个 Feature，行大小与无此字段时相同（32 字节）。
    pub word: u8,
    /// 字内掩码（`1 << 声明顺序 % 64`）。
    pub mask: u64,
    /// 默认值。
    pub default: bool,
    /// 阶段。
    pub stage: Stage,
    /// 是否锁定为默认值（`GA` / `Deprecated` 为 `true`）。
    pub lock_to_default: bool,
}

/// 一个 Feature set：用 `#[derive(FeatureSet)]` 声明的无字段 enum，每个变体带 `#[stage(…)]`。
///
/// 已密封——只有 derive 能实现。下游把它当作 [`FeatureGate<S>`] 的类型参数，并用 derive 在
/// enum 上生成的方法读元数据（`ALL`、`name`、`stage`、`since`、`enabled_by_default`）。
/// enum 需要 `Copy`；derive 不替你生成 `Debug` / `Clone` / `Copy`，避免与你自己的 derive 冲突。
///
/// # 语法
///
/// `#[stage(Stage)]`，需要时追加 `default = <bool>` 与 `since = "<版本>"`（顺序随意）。
/// 阶段决定默认值与锁定，没有单独的 `lock` 开关：
///
/// - `Alpha`：默认关，可自由开关；
/// - `Beta`：默认开，可自由开关；
/// - `GA`：恒为开启且锁定，不能声明 `default`；
/// - `Deprecated`：自动锁定，`default` 必须声明（已 GA 的 `true`，已移除的 `false`）。
///
/// `Alpha` / `Beta` 可以显式偏离阶段默认；`since` 是进入当前阶段的服务版本，只进元数据。
///
/// ```
/// use feature_gates::{FeatureGate, FeatureSet, Stage};
///
/// /// 应用级 Feature。
/// #[derive(Debug, Clone, Copy, FeatureSet)]
/// pub enum AppFeatures {
///     /// 是否开启 CompactHashCheck（Alpha 实验特性）
///     #[stage(Alpha)]
///     CompactHashCheck,
///     /// 是否启用租约检查点（Beta，默认开启）
///     #[stage(Beta, since = "1.4.0")]
///     LeaseCheckpoint,
///     /// TxnModeWriteWithSharedBuffer（GA：恒为开启、自动锁定）
///     #[stage(GA)]
///     TxnModeWriteWithSharedBuffer,
///     /// LegacyV1：已下线，开关只为兼容保留
///     #[stage(Deprecated, default = false)]
///     LegacyV1,
/// }
///
/// let gate: FeatureGate<AppFeatures> = "CompactHashCheck=true".parse().unwrap();
///
/// assert!(gate.is_enabled(AppFeatures::CompactHashCheck));
/// assert!(gate.is_enabled(AppFeatures::LeaseCheckpoint)); // Beta 默认开
/// assert!(gate.is_enabled(AppFeatures::TxnModeWriteWithSharedBuffer)); // 锁定项恒为默认值
/// assert!(!gate.is_enabled(AppFeatures::LegacyV1));
///
/// // 元数据是 enum 上的方法
/// assert_eq!(AppFeatures::LeaseCheckpoint.stage(), Stage::Beta);
/// assert_eq!(AppFeatures::LeaseCheckpoint.since(), Some("1.4.0"));
/// assert_eq!(AppFeatures::LegacyV1.name(), "LegacyV1");
/// assert_eq!(AppFeatures::ALL.len(), 4);
/// ```
///
/// # 编译期诊断
///
/// 违规由 derive 在出错的 token 上报错（带 span），每条规则一个 `compile_fail` doctest：
///
/// 缺少 `#[stage]`：
///
/// ```compile_fail
/// use feature_gates::FeatureSet;
/// #[derive(Clone, Copy, FeatureSet)]
/// pub enum S { X }
/// ```
///
/// `GA` 声明默认值：
///
/// ```compile_fail
/// use feature_gates::FeatureSet;
/// #[derive(Clone, Copy, FeatureSet)]
/// pub enum S { #[stage(GA, default = false)] X }
/// ```
///
/// `Deprecated` 不声明默认值：
///
/// ```compile_fail
/// use feature_gates::FeatureSet;
/// #[derive(Clone, Copy, FeatureSet)]
/// pub enum S { #[stage(Deprecated)] X }
/// ```
///
/// 未知的阶段或 key：
///
/// ```compile_fail
/// use feature_gates::FeatureSet;
/// #[derive(Clone, Copy, FeatureSet)]
/// pub enum S { #[stage(Beta, until = "2.0")] X }
/// ```
///
/// 超过 256 个 Feature（名字索引每 Feature 4 个 `u16` 槽）：
///
/// ```compile_fail
/// use feature_gates::FeatureSet;
/// macro_rules! many {
///     ($($f:ident),* $(,)?) => {
///         #[derive(Clone, Copy, FeatureSet)]
///         enum TooMany { $(#[stage(Alpha)] $f),* }
///     };
/// }
/// many!(
///     F000, F001, F002, F003, F004, F005, F006, F007, F008, F009,
///     F010, F011, F012, F013, F014, F015, F016, F017, F018, F019,
///     F020, F021, F022, F023, F024, F025, F026, F027, F028, F029,
///     F030, F031, F032, F033, F034, F035, F036, F037, F038, F039,
///     F040, F041, F042, F043, F044, F045, F046, F047, F048, F049,
///     F050, F051, F052, F053, F054, F055, F056, F057, F058, F059,
///     F060, F061, F062, F063, F064, F065, F066, F067, F068, F069,
///     F070, F071, F072, F073, F074, F075, F076, F077, F078, F079,
///     F080, F081, F082, F083, F084, F085, F086, F087, F088, F089,
///     F090, F091, F092, F093, F094, F095, F096, F097, F098, F099,
///     F100, F101, F102, F103, F104, F105, F106, F107, F108, F109,
///     F110, F111, F112, F113, F114, F115, F116, F117, F118, F119,
///     F120, F121, F122, F123, F124, F125, F126, F127, F128, F129,
///     F130, F131, F132, F133, F134, F135, F136, F137, F138, F139,
///     F140, F141, F142, F143, F144, F145, F146, F147, F148, F149,
///     F150, F151, F152, F153, F154, F155, F156, F157, F158, F159,
///     F160, F161, F162, F163, F164, F165, F166, F167, F168, F169,
///     F170, F171, F172, F173, F174, F175, F176, F177, F178, F179,
///     F180, F181, F182, F183, F184, F185, F186, F187, F188, F189,
///     F190, F191, F192, F193, F194, F195, F196, F197, F198, F199,
///     F200, F201, F202, F203, F204, F205, F206, F207, F208, F209,
///     F210, F211, F212, F213, F214, F215, F216, F217, F218, F219,
///     F220, F221, F222, F223, F224, F225, F226, F227, F228, F229,
///     F230, F231, F232, F233, F234, F235, F236, F237, F238, F239,
///     F240, F241, F242, F243, F244, F245, F246, F247, F248, F249,
///     F250, F251, F252, F253, F254, F255, F256,
/// );
/// ```
pub trait FeatureSet: __sealed::Sealed + Copy + 'static {
    /// 位集类型：≤ 64 个 Feature 为 `u64`，否则 `[u64; N]`。
    #[doc(hidden)]
    type Bits: Bits;
    /// 全部 Feature 的元数据行，下标即位序号（声明顺序）。
    #[doc(hidden)]
    const META: &'static [Meta];
    /// 全部变体，顺序与 `META` 一致。
    #[doc(hidden)]
    const ALL: &'static [Self];
    /// 默认开启的位。
    #[doc(hidden)]
    const DEFAULT_BITS: Self::Bits;
    /// 锁定 Feature 的位。
    #[doc(hidden)]
    const LOCKED_MASK: Self::Bits;
    /// 锁定且默认开启的位；[`FeatureGate::from_bits`] 归一化时无条件生效。
    #[doc(hidden)]
    const LOCKED_ON_BITS: Self::Bits;
    /// 该变体在位集里的位。
    #[doc(hidden)]
    fn bit(self) -> Bit;
    /// 按名查 [`Meta`]：由 derive 生成（≤ [`LINEAR_SCAN_MAX`] 个 Feature 时线性扫描，否则走
    /// 编译期哈希索引 [`lookup`]）；单态化后只保留一条路径。
    #[doc(hidden)]
    fn lookup(name: &str) -> Option<&'static Meta>;
}

/// 解析 `--feature-gates` 时的错误。
///
/// `#[non_exhaustive]`（枚举与各变体）：下游 `match` 需要通配分支；变体只能由解析失败产生，
/// 以后加变体或字段都不是破坏性变更。
///
/// ```compile_fail,E0004
/// use feature_gates::{Error, FeatureGate, FeatureSet};
/// # fn main() {
/// #[derive(Clone, Copy, FeatureSet)]
/// pub enum S {
///     #[stage(Alpha)]
///     A,
/// }
/// let error: FeatureGate<S> = "Nope=true".parse().unwrap_err();
/// match error {
///     Error::UnknownFeature { .. } => {}
///     Error::InvalidFormat { .. } => {}
///     Error::LockedFeature { .. } => {}
/// }
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 出现了未知的 Feature 名。
    #[non_exhaustive]
    UnknownFeature {
        /// 输入中的名字。
        name: String,
        /// 该 Feature set 中全部已知 Feature 名。
        known: Vec<&'static str>,
    },
    /// 某个 `Name=value` 对格式非法。
    #[non_exhaustive]
    InvalidFormat {
        /// 出错的那一对原始文本。
        raw: String,
        /// 失败原因。
        reason: &'static str,
    },
    /// 试图把锁定 Feature 改成非默认值。
    #[non_exhaustive]
    LockedFeature {
        /// Feature 名。
        name: &'static str,
        /// 锁定的默认值。
        default: bool,
        /// 请求的值。
        requested: bool,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownFeature { name, known } => {
                write!(f, "unknown feature: {name} (known: {})", known.join(", "))
            }
            Error::InvalidFormat { raw, reason } => {
                write!(f, "invalid format: {raw} ({reason})")
            }
            Error::LockedFeature {
                name,
                default,
                requested,
            } => write!(
                f,
                "feature {name} is locked to its default {default}; cannot set it to {requested}"
            ),
        }
    }
}

impl std::error::Error for Error {}

// ==================== 编译期索引 ====================

/// 名字 → [`Meta`] 的编译期哈希索引（开放寻址，线性探测），`N` 个槽（2 的幂）。
///
/// 构建完全发生在 const 求值期：运行时没有任何构建成本，也不分配。槽内存 `META` 下标 + 1，
/// 0 表示空槽。`N` 由 derive 按 Feature 数选定（[`index_slot_count`]），所以表的大小随 set
/// 自适应：64 个 Feature 是 512 字节，而不是固定的大表。
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct NameIndex<const N: usize> {
    /// 探测窗口掩码：`N − 1`（`N` 是 2 的幂），按 Feature 数量在编译期选定。
    mask: u32,
    slots: [u16; N],
}

/// 索引表最大槽数（2 的幂）：每 Feature 4 个槽 × 最多 256 个 Feature。
#[doc(hidden)]
pub const NAME_INDEX_SLOTS: usize = 1024;

/// Feature 数上限：名字索引每 Feature 4 个 `u16` 槽，`NAME_INDEX_SLOTS / 4`。
#[doc(hidden)]
pub const MAX_FEATURES: usize = NAME_INDEX_SLOTS / 4;

/// Feature 数不超过它时按名查询走线性扫描：几次内联比较比一次哈希加两次依赖加载更快。
/// 实测分界在 4 左右（见 `benches/gate.rs` 的 `small` 组）。
#[doc(hidden)]
pub const LINEAR_SCAN_MAX: usize = 4;

/// 探测窗口按 Feature 数量自适应：`next_pow2(4·n)`，夹在 `[8, NAME_INDEX_SLOTS]`。
///
/// Feature 通常很少（0–64 个）：少量时整张表落在一个缓存行内，探测约 1 次；
/// 64 个时装载因子 0.25，平均约 1.2 次探测。
#[doc(hidden)]
pub const fn index_slot_count(n: usize) -> usize {
    let mut count = 8;
    while count < 4 * n && count < NAME_INDEX_SLOTS {
        count *= 2;
    }
    count
}

/// 名字哈希：每 8 字节一次乘法，再做 splitmix64 风格的终混。
///
/// 与逐字节 FNV 相比，乘法次数减少 8 倍；终混保证低位也依赖全部输入位，
/// 所以 `F00`…`F63` 这类只差尾部的名字也能均匀散开。
///
/// 这是 const 求值期（构建索引）用的定义；运行时查询用 [`hash_name_rt`]，两者必须逐位相同
/// （`hash_runtime_matches_const` 以确定性随机输入门禁）。
#[doc(hidden)]
pub const fn hash_name(bytes: &[u8]) -> u64 {
    const M: u64 = 0x100000001b3;
    let mut h: u64 = 0xcbf29ce484222325 ^ (bytes.len() as u64);
    let mut i = 0;
    while i + 8 <= bytes.len() {
        let mut k: u64 = 0;
        let mut j = 0;
        while j < 8 {
            k |= (bytes[i + j] as u64) << (8 * j);
            j += 1;
        }
        h = (h ^ k).wrapping_mul(M);
        i += 8;
    }
    let mut k: u64 = 0;
    while i < bytes.len() {
        k |= (bytes[i] as u64) << (8 * (i & 7));
        i += 1;
    }
    mix((h ^ k).wrapping_mul(M))
}

/// [`hash_name`] 的运行时版本：同样的算术，写成 `chunks_exact` + `from_le_bytes`，
/// 让 LLVM 发出真正的 8 字节加载——const 版本逐字节拼字，编译出来是 5 次 `movzbl` + `shl` + `or`，
/// 而且 112 条指令无法内联。短名字快约 2 倍。
#[doc(hidden)]
#[inline]
pub fn hash_name_rt(bytes: &[u8]) -> u64 {
    const M: u64 = 0x100000001b3;
    let mut h: u64 = 0xcbf29ce484222325 ^ (bytes.len() as u64);
    let (words, tail) = bytes.as_chunks::<8>();
    for c in words {
        h = (h ^ u64::from_le_bytes(*c)).wrapping_mul(M);
    }
    let mut k: u64 = 0;
    for (i, &b) in tail.iter().enumerate() {
        k |= (b as u64) << (8 * i);
    }
    mix((h ^ k).wrapping_mul(M))
}

/// 终混（splitmix64 风格）。
#[inline(always)]
const fn mix(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^= h >> 33;
    h
}

/// 从 `META` 构建 `N` 槽的名字索引；`N` 必须是 [`index_slot_count`] 给出的值（const 断言）。
#[doc(hidden)]
pub const fn build_name_index<const N: usize>(meta: &[Meta]) -> NameIndex<N> {
    assert!(
        N == index_slot_count(meta.len()),
        "NameIndex slot count must be index_slot_count(META.len())"
    );
    let mut idx = NameIndex {
        mask: (N - 1) as u32,
        slots: [0; N],
    };
    let m = N - 1;
    let mut i = 0;
    while i < meta.len() {
        let mut slot = (hash_name(meta[i].name.as_bytes()) as usize) & m;
        while idx.slots[slot] != 0 {
            slot = (slot + 1) & m;
        }
        idx.slots[slot] = (i + 1) as u16;
        i += 1;
    }
    idx
}

/// 在 `N` 槽的编译期哈希索引里按名查：一次哈希、平均约 1.2 次探测、一次字符串比较。
#[doc(hidden)]
#[inline]
pub fn lookup<const N: usize>(
    meta: &'static [Meta],
    idx: &NameIndex<N>,
    name: &str,
) -> Option<&'static Meta> {
    let bytes = name.as_bytes();
    let mask = idx.mask as usize;
    let mut slot = (hash_name_rt(bytes) as usize) & mask;
    loop {
        let entry = idx.slots[slot];
        if entry == 0 {
            return None;
        }
        let found = &meta[entry as usize - 1];
        if found.name.as_bytes() == bytes {
            return Some(found);
        }
        slot = (slot + 1) & mask;
    }
}

// ==================== Mask ====================

/// 属于某个 set 的位掩码，供 [`FeatureGate::any_enabled`] / [`FeatureGate::all_enabled`] 使用。
///
/// 只能由该 set 自己的 Feature 组合而成（[`Mask::of`]、[`Mask::NONE`]、`|`），
/// 所以批量查询不可能读到 set 之外的位。
#[repr(transparent)]
pub struct Mask<S: FeatureSet> {
    bits: S::Bits,
    _marker: PhantomData<fn() -> S>,
}

impl<S: FeatureSet> Mask<S> {
    /// 空掩码：对任何 gate，`any_enabled` 为 `false`，`all_enabled` 为 `true`。
    pub const NONE: Self = Mask {
        bits: S::Bits::ZERO,
        _marker: PhantomData,
    };

    /// 单个 Feature 的掩码。
    #[must_use]
    #[inline]
    pub fn of(feature: S) -> Self {
        Mask {
            bits: S::Bits::from_bit(feature.bit()),
            _marker: PhantomData,
        }
    }

    /// 掩码的裸位（只含 set 内已声明的位）。
    #[doc(hidden)]
    #[inline(always)]
    pub const fn bits(&self) -> S::Bits {
        self.bits
    }
}

impl<S: FeatureSet> Clone for Mask<S> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: FeatureSet> Copy for Mask<S> {}

impl<S: FeatureSet> std::ops::BitOr for Mask<S> {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Mask {
            bits: self.bits.or(rhs.bits),
            _marker: PhantomData,
        }
    }
}

impl<S: FeatureSet> std::ops::BitOrAssign for Mask<S> {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.bits = self.bits.or(rhs.bits);
    }
}

impl<S: FeatureSet> fmt::Debug for Mask<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mask({:?})", self.bits)
    }
}

// ==================== Frozen Gate ====================

/// 冻结后的 Feature Gate：set 中每个 Feature 的生效值快照。
///
/// `Copy`（位集宽度随 set 的 Feature 数自适应：≤ 64 个为一个 `u64`），无条件 `Send + Sync`。
/// 入口有两个：从字符串解析（[`FromStr`](core::str::FromStr)，等价于 [`DEFAULT`](Self::DEFAULT) 加一层
/// [`with_overrides`](Self::with_overrides)），或在已有 gate 上再叠一层
/// `gate.with_overrides(raw)?`——后一层覆盖前一层，同一层内最后一对生效。
///
/// # 不变量
///
/// 存储位里每个锁定位都等于它的默认值。只有两个构造点，各自保证这一点：
/// [`with_overrides`](Self::with_overrides) 拒绝覆盖锁定项，[`from_bits`](Self::from_bits)
/// 把锁定位归一化。因此**所有查询都是对存储位的纯位测试**，彼此必然一致，
/// 单次查询没有任何额外开销。
#[repr(transparent)]
pub struct FeatureGate<S: FeatureSet> {
    bits: S::Bits,
    _marker: PhantomData<fn() -> S>,
}

impl<S: FeatureSet> Clone for FeatureGate<S> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: FeatureSet> Copy for FeatureGate<S> {}

impl<S: FeatureSet> FeatureGate<S> {
    /// 编译期默认 gate：每个 Feature 取阶段决定的默认值。
    pub const DEFAULT: Self = FeatureGate {
        bits: S::DEFAULT_BITS,
        _marker: PhantomData,
    };

    /// 用裸位集构造，并把锁定位归一化为各自的默认值——这是不变量的第二个构造点。
    #[doc(hidden)]
    #[inline]
    pub fn from_bits(bits: S::Bits) -> Self {
        FeatureGate {
            bits: bits.overlay(S::LOCKED_MASK, S::LOCKED_ON_BITS),
            _marker: PhantomData,
        }
    }

    /// 位集。因为不变量已成立，它同时就是生效值；`from_bits(bits())` 幂等。
    #[doc(hidden)]
    #[inline(always)]
    pub const fn bits(&self) -> S::Bits {
        self.bits
    }

    /// 解析 `--feature-gates=Name1=true,Name2=false` 并叠加到本 gate 上（原地不变，返回新 gate）。
    ///
    /// - **零堆分配**：只用两个位集寄存器累积
    /// - **原子**：任何校验失败时返回 [`Error`]，本 gate 不变
    /// - **last-write-wins**：同名 Feature 多次出现，最后一次生效
    /// - 空输入（`""`、`",,,"`、纯空白）是 no-op
    ///
    /// 语法：`Name=true|false`，逗号分隔，`Name` 两端与值两端的空白会被裁剪。
    ///
    /// # Errors
    ///
    /// 格式非法、未知 Feature 或覆盖锁定 Feature 时返回 [`Error`]。
    ///
    /// ```
    /// use feature_gates::{FeatureGate, FeatureSet};
    ///
    /// #[derive(Clone, Copy, FeatureSet)]
    /// pub enum AppFeatures {
    ///     #[stage(Alpha)]
    ///     CompactHashCheck,
    ///     #[stage(Beta)]
    ///     LeaseCheckpoint,
    /// }
    ///
    /// // 多层来源：后一层覆盖前一层
    /// let config_file = "CompactHashCheck=true";
    /// let cli = "LeaseCheckpoint=false,CompactHashCheck=false";
    /// let gate = FeatureGate::<AppFeatures>::DEFAULT
    ///     .with_overrides(config_file)?
    ///     .with_overrides(cli)?;
    ///
    /// assert!(!gate.is_enabled(AppFeatures::CompactHashCheck)); // 命令行覆盖了配置文件
    /// assert!(!gate.is_enabled(AppFeatures::LeaseCheckpoint));
    /// # Ok::<(), feature_gates::Error>(())
    /// ```
    pub fn with_overrides(self, raw: &str) -> Result<Self, Error> {
        let mut touched = S::Bits::ZERO;
        let mut set_bits = S::Bits::ZERO;

        // 热路径每对只做：按 ',' 切分、按 '=' 切分、两端 trim、哈希查表、位运算。
        // 错误文本（裁剪后的原始对）只在冷路径计算。
        for pair in raw.split(',') {
            let Some((name_str, val_str)) = pair.split_once('=') else {
                if pair.trim().is_empty() {
                    continue;
                }
                return Err(cold_invalid_format(pair.trim(), "missing '='"));
            };
            let name_str = trim(name_str);
            if name_str.is_empty() {
                return Err(cold_invalid_format(pair.trim(), "missing feature name"));
            }
            let value = match trim(val_str) {
                "true" => true,
                "false" => false,
                _ => {
                    return Err(cold_invalid_format(
                        pair.trim(),
                        "value must be true or false",
                    ));
                }
            };
            let meta = match S::lookup(name_str) {
                Some(m) => m,
                None => return Err(cold_unknown_feature(name_str, S::META)),
            };
            if meta.lock_to_default && value != meta.default {
                return Err(cold_locked(meta.name, meta.default, value));
            }

            let bit = Bit {
                word: meta.word,
                mask: meta.mask,
            };
            touched.set(bit);
            if value {
                set_bits.set(bit);
            } else {
                set_bits.clear(bit);
            }
        }

        Ok(FeatureGate {
            bits: self.bits.overlay(touched, set_bits),
            _marker: PhantomData,
        })
    }

    /// 单 Feature 查询：编译为一次位测试。传入常量变体（`Set::X`）时掩码在编译期折叠成立即数。
    #[inline(always)]
    #[must_use]
    pub fn is_enabled(&self, feature: S) -> bool {
        self.bits.get(feature.bit())
    }

    /// 按名字查询（编译期哈希索引）；未知名字返回 `None`。
    pub fn is_enabled_named(&self, name: &str) -> Option<bool> {
        S::lookup(name).map(|m| {
            self.bits.get(Bit {
                word: m.word,
                mask: m.mask,
            })
        })
    }

    /// `mask` 中任一位为 1 即为 `true`，编译为一次位测试。
    #[inline(always)]
    #[must_use]
    pub fn any_enabled(&self, mask: Mask<S>) -> bool {
        self.bits.intersects(mask.bits)
    }

    /// `mask` 中所有位均为 1 才为 `true`，编译为一次位测试。
    #[inline(always)]
    #[must_use]
    pub fn all_enabled(&self, mask: Mask<S>) -> bool {
        self.bits.contains(mask.bits)
    }

    /// 遍历全部 Feature 与当前生效值（锁定项恒为默认值），顺序即声明顺序。
    pub fn known_features(&self) -> impl Iterator<Item = (S, bool)> + '_ {
        S::ALL.iter().map(move |f| (*f, self.is_enabled(*f)))
    }
}

impl<S: FeatureSet> std::str::FromStr for FeatureGate<S> {
    type Err = Error;

    /// 从默认值出发解析一层：等价于 [`FeatureGate::DEFAULT`] 加一层
    /// [`with_overrides`](FeatureGate::with_overrides)。也是 clap 的直接入口——
    /// `#[arg(long)] feature_gates: Option<FeatureGate<S>>` 不需要 `value_parser`。
    fn from_str(raw: &str) -> Result<Self, Error> {
        Self::DEFAULT.with_overrides(raw)
    }
}

impl<S: FeatureSet> Default for FeatureGate<S> {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl<S: FeatureSet> fmt::Debug for FeatureGate<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FeatureGate { ")?;
        let mut first = true;
        for meta in S::META {
            if !first {
                f.write_str(", ")?;
            }
            first = false;
            f.write_str(meta.name)?;
            let on = self.bits.get(Bit {
                word: meta.word,
                mask: meta.mask,
            });
            f.write_str(if on { ": true" } else { ": false" })?;
        }
        f.write_str(" }")
    }
}

// ==================== 解析辅助 ====================

/// `str::trim` 的 ASCII 快路径。Feature 名与值在 ASCII 范围内时与 `str::trim` 语义完全相同
/// （二者都只裁剪 `空格 \t \n \r \f`），但 `trim_ascii` 是 SWAR 实现、不经过 `Chars`；
/// 非 ASCII 输入退回 Unicode 感知的 `trim`，行为不变。
#[inline]
fn trim(s: &str) -> &str {
    if s.is_ascii() {
        s.trim_ascii()
    } else {
        s.trim()
    }
}

// ==================== 冷路径辅助 ====================

#[cold]
#[inline(never)]
fn cold_invalid_format(pair: &str, reason: &'static str) -> Error {
    Error::InvalidFormat {
        raw: pair.to_owned(),
        reason,
    }
}

#[cold]
#[inline(never)]
fn cold_unknown_feature(name: &str, meta: &[Meta]) -> Error {
    Error::UnknownFeature {
        name: name.to_owned(),
        known: meta.iter().map(|m| m.name).collect(),
    }
}

#[cold]
#[inline(never)]
fn cold_locked(name: &'static str, default: bool, requested: bool) -> Error {
    Error::LockedFeature {
        name,
        default,
        requested,
    }
}

// ==================== 测试 ====================
// 依赖 derive 的测试在 `tests/gate.rs`：derive 展开出的是 `::feature_gates::…` 路径，
// 在本 crate 内部无法解析（与 serde 相同）。这里只留不依赖 derive 的纯内部检查。

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_slot_count_adapts_to_feature_count() {
        // 探测窗口随数量自适应，夹在 [8, NAME_INDEX_SLOTS]。
        for (n, slots) in [
            (0, 8),
            (1, 8),
            (2, 8),
            (3, 16),
            (16, 64),
            (33, 256),
            (64, 256),
            (65, 512),
            (128, 512),
            (256, 1024),
            (1000, 1024),
        ] {
            assert_eq!(index_slot_count(n), slots, "n = {n}");
        }
    }

    #[test]
    fn hash_runtime_matches_const() {
        // 索引在 const 求值期用 `hash_name` 构建，运行时用 `hash_name_rt` 探测：
        // 两者对任何输入都必须逐位相同，否则查表落错槽。
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut buf = [0u8; 80];
        for len in 0..=80 {
            for _ in 0..64 {
                for b in &mut buf[..len] {
                    *b = (next() & 0xff) as u8;
                }
                assert_eq!(
                    hash_name(&buf[..len]),
                    hash_name_rt(&buf[..len]),
                    "len {len}"
                );
            }
        }
        for name in [
            "",
            "A",
            "F00",
            "F63",
            "TxnModeWriteWithSharedBuffer",
            "LeaseCheckpoint",
        ] {
            assert_eq!(hash_name(name.as_bytes()), hash_name_rt(name.as_bytes()));
        }
    }

    #[test]
    fn hash_spreads_suffix_only_names() {
        // 64 个只差尾部的名字，首页冲突总量必须有界。
        // 均匀哈希的期望值：256 · (1 − (255/256)^64) ≈ 56.6；留 4 的余量。
        let mask = 255;
        let mut homes: Vec<usize> = (0..64)
            .map(|i| (hash_name(format!("F{i:02}").as_bytes()) as usize) & mask)
            .collect();
        homes.sort_unstable();
        homes.dedup();
        assert!(
            homes.len() >= 52,
            "64 个名字只落到 {} 个首页槽",
            homes.len()
        );
    }

    #[test]
    fn wide_bits_match_u64_semantics() {
        // 对落在第一个字里的位，[u64; 2] 与 u64 的每个操作结果一致。
        let bit = Bit {
            word: 0,
            mask: 1 << 3,
        };
        let mut narrow = 0u64;
        let mut wide = [0u64; 2];
        narrow.set(bit);
        wide.set(bit);
        assert!(narrow.get(bit) && wide.get(bit));
        narrow.clear(bit);
        wide.clear(bit);
        assert!(!narrow.get(bit) && !wide.get(bit));
        // overlay = (self & !touched) | set：touched 位取 set 的值，其余保留 self
        assert_eq!((1u64 << 2).overlay(1 << 3, 1 << 3), (1 << 2) | (1 << 3));
        assert_eq!((1u64 << 2).overlay(1 << 3, 0), 1 << 2);
        assert_eq!(
            [1u64 << 2, 5].overlay([1 << 3, 0], [1 << 3, 0]),
            [(1 << 2) | (1 << 3), 5]
        );
        assert_eq!(
            [0u64, 0].overlay([1 << 3, 1 << 7], [1 << 3, 1 << 7]),
            [1 << 3, 1 << 7]
        );
        assert_eq!(
            [0u64, 0].overlay([1 << 3, 1 << 7], [0, 1 << 7]),
            [0, 1 << 7]
        );
        assert!(narrow.intersects(0) == wide.intersects([0; 2]));
        assert!(narrow.contains(0) == wide.contains([0; 2]));
        // 第二个字的位与第一个字互不影响。
        let far = Bit {
            word: 1,
            mask: 1 << 7,
        };
        wide.set(far);
        assert!(wide.get(far));
        assert!(!wide.get(Bit { word: 1, mask: 1 }));
        assert_eq!(<[u64; 2] as Bits>::from_bit(far), [0, 1 << 7]);
        assert_eq!(wide.or([1, 0]), [1, 1 << 7]);
    }
}
