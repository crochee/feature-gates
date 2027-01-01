// README 即 crate 文档：rustdoc 把它当作根页渲染，其中的 Rust 代码块都是 doctest，
// 与 `cargo test --doc` 一起跑，文档不可能和接口漂移。
#![doc = include_str!("../../../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fmt;
use std::marker::PhantomData;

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
/// （数量 ≤ 64、名字与 `META` 一致、位序号即声明顺序）对全部实现成立。
#[doc(hidden)]
pub mod __sealed {
    /// 密封 trait；下游不应也无法实现。
    pub trait Sealed {}
}

/// derive 生成的元数据行：库内部按它解析与查询，不是公开 API。
///
/// 不是 `#[non_exhaustive]`：derive 在另一个 crate 里以结构体字面量构造它。
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Meta {
    /// Feature 名，即 `--feature-gates` 中使用的变体名。
    pub name: &'static str,
    /// 位掩码：`1 << 声明顺序`。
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
/// enum 上生成的方法读元数据（`ALL`、`name`、`stage`、`since`、`default`）与构造 builder。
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
/// let mut builder = AppFeatures::builder();
/// builder.try_parse("CompactHashCheck=true").unwrap();
/// let gate = builder.build();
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
/// 超过 64 个 Feature：
///
/// ```compile_fail
/// use feature_gates::FeatureSet;
/// #[derive(Clone, Copy, FeatureSet)]
/// pub enum TooMany {
///     #[stage(Alpha)] F00, #[stage(Alpha)] F01, #[stage(Alpha)] F02,
///     #[stage(Alpha)] F03, #[stage(Alpha)] F04, #[stage(Alpha)] F05,
///     #[stage(Alpha)] F06, #[stage(Alpha)] F07, #[stage(Alpha)] F08,
///     #[stage(Alpha)] F09, #[stage(Alpha)] F10, #[stage(Alpha)] F11,
///     #[stage(Alpha)] F12, #[stage(Alpha)] F13, #[stage(Alpha)] F14,
///     #[stage(Alpha)] F15, #[stage(Alpha)] F16, #[stage(Alpha)] F17,
///     #[stage(Alpha)] F18, #[stage(Alpha)] F19, #[stage(Alpha)] F20,
///     #[stage(Alpha)] F21, #[stage(Alpha)] F22, #[stage(Alpha)] F23,
///     #[stage(Alpha)] F24, #[stage(Alpha)] F25, #[stage(Alpha)] F26,
///     #[stage(Alpha)] F27, #[stage(Alpha)] F28, #[stage(Alpha)] F29,
///     #[stage(Alpha)] F30, #[stage(Alpha)] F31, #[stage(Alpha)] F32,
///     #[stage(Alpha)] F33, #[stage(Alpha)] F34, #[stage(Alpha)] F35,
///     #[stage(Alpha)] F36, #[stage(Alpha)] F37, #[stage(Alpha)] F38,
///     #[stage(Alpha)] F39, #[stage(Alpha)] F40, #[stage(Alpha)] F41,
///     #[stage(Alpha)] F42, #[stage(Alpha)] F43, #[stage(Alpha)] F44,
///     #[stage(Alpha)] F45, #[stage(Alpha)] F46, #[stage(Alpha)] F47,
///     #[stage(Alpha)] F48, #[stage(Alpha)] F49, #[stage(Alpha)] F50,
///     #[stage(Alpha)] F51, #[stage(Alpha)] F52, #[stage(Alpha)] F53,
///     #[stage(Alpha)] F54, #[stage(Alpha)] F55, #[stage(Alpha)] F56,
///     #[stage(Alpha)] F57, #[stage(Alpha)] F58, #[stage(Alpha)] F59,
///     #[stage(Alpha)] F60, #[stage(Alpha)] F61, #[stage(Alpha)] F62,
///     #[stage(Alpha)] F63, #[stage(Alpha)] F64,
/// }
/// ```
pub trait FeatureSet: __sealed::Sealed + Copy + 'static {
    /// 全部 Feature 的元数据行，下标即位序号（声明顺序）。
    #[doc(hidden)]
    const META: &'static [Meta];
    /// 全部变体，顺序与 `META` 一致。
    #[doc(hidden)]
    const ALL: &'static [Self];
    /// 该变体的位掩码：`1 << 声明顺序`。
    #[doc(hidden)]
    fn mask(self) -> u64;

    /// 由各 [`Meta::default`] 汇总的默认 bitset。
    #[doc(hidden)]
    const DEFAULT_BITS: u64 = compute_default_bits(Self::META);
    /// 所有锁定 Feature 的位掩码。
    #[doc(hidden)]
    const LOCKED_MASK: u64 = compute_locked_mask(Self::META);
    /// 锁定且默认开启的位；[`FeatureGate::from_bits`] 归一化时无条件生效。
    #[doc(hidden)]
    const LOCKED_ON_BITS: u64 = compute_locked_on_bits(Self::META);
    /// 名字索引，从 `META` 派生（见 [`NameIndex`]）。
    #[doc(hidden)]
    const NAME_INDEX: NameIndex = build_name_index(Self::META);

    /// 按名查 [`Meta`]。Feature 不超过 [`LINEAR_SCAN_MAX`] 时线性扫描（比哈希快），
    /// 否则走编译期哈希索引：一次哈希、平均约 1.2 次探测、一次字符串比较。
    /// 分支条件是 set 的常量，monomorphization 后只保留一条路径。
    #[doc(hidden)]
    #[inline]
    fn lookup(name: &str) -> Option<&'static Meta> {
        if Self::META.len() <= LINEAR_SCAN_MAX {
            return Self::META.iter().find(|m| m.name == name);
        }
        let bytes = name.as_bytes();
        let idx = &Self::NAME_INDEX;
        let mask = idx.mask as usize;
        let mut slot = (hash_name(bytes) as usize) & mask;
        loop {
            let entry = idx.slots[slot];
            if entry == 0 {
                return None;
            }
            let meta = &Self::META[entry as usize - 1];
            if meta.name.as_bytes() == bytes {
                return Some(meta);
            }
            slot = (slot + 1) & mask;
        }
    }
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
/// let error = FeatureGate::<S>::parse("Nope=true").unwrap_err();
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

/// 由元数据汇总默认 bitset（`default == true` 的位）。
#[doc(hidden)]
pub const fn compute_default_bits(meta: &[Meta]) -> u64 {
    let mut bits = 0u64;
    let mut i = 0;
    while i < meta.len() {
        if meta[i].default {
            bits |= meta[i].mask;
        }
        i += 1;
    }
    bits
}

/// 由元数据汇总「锁定且默认开启」的位。
#[doc(hidden)]
pub const fn compute_locked_on_bits(meta: &[Meta]) -> u64 {
    let mut b = 0u64;
    let mut i = 0;
    while i < meta.len() {
        if meta[i].lock_to_default && meta[i].default {
            b |= meta[i].mask;
        }
        i += 1;
    }
    b
}

/// 名字 → [`Meta`] 的编译期哈希索引（开放寻址，线性探测）。
///
/// 构建完全发生在 const 求值期：每个 set 在二进制里只是一个 256 字节以内的静态表，
/// 运行时没有任何构建成本，也不分配。槽内存 `META` 下标 + 1，0 表示空槽。
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct NameIndex {
    /// 探测窗口掩码：槽数（2 的幂）− 1，按 Feature 数量在编译期选定。
    mask: u32,
    slots: [u8; NAME_INDEX_SLOTS],
}

/// 索引表最大槽数（2 的幂）。
#[doc(hidden)]
pub const NAME_INDEX_SLOTS: usize = 256;

/// Feature 数不超过它时按名查询走线性扫描：几次内联比较比一次哈希加两次依赖加载更快。
/// 实测分界在 4 左右（见 `benches/gate.rs` 的 `small` 组）。
#[doc(hidden)]
pub const LINEAR_SCAN_MAX: usize = 4;

/// 探测窗口按 Feature 数量自适应：`next_pow2(4·n)`，夹在 `[8, 256]`。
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
    h = (h ^ k).wrapping_mul(M);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^= h >> 33;
    h
}

/// 从 `META` 构建名字索引（trait 默认值在 const 上下文调用）。
#[doc(hidden)]
pub const fn build_name_index(meta: &[Meta]) -> NameIndex {
    let mask = (index_slot_count(meta.len()) - 1) as u32;
    let mut idx = NameIndex {
        mask,
        slots: [0; NAME_INDEX_SLOTS],
    };
    let m = mask as usize;
    let mut i = 0;
    while i < meta.len() {
        let mut slot = (hash_name(meta[i].name.as_bytes()) as usize) & m;
        while idx.slots[slot] != 0 {
            slot = (slot + 1) & m;
        }
        idx.slots[slot] = (i + 1) as u8;
        i += 1;
    }
    idx
}

/// 由元数据汇总全部已声明 Feature 的位掩码。
#[doc(hidden)]
pub const fn compute_all_masks(meta: &[Meta]) -> u64 {
    let mut m = 0u64;
    let mut i = 0;
    while i < meta.len() {
        m |= meta[i].mask;
        i += 1;
    }
    m
}

/// 由元数据汇总锁定 Feature 的位掩码。
#[doc(hidden)]
pub const fn compute_locked_mask(meta: &[Meta]) -> u64 {
    let mut m = 0u64;
    let mut i = 0;
    while i < meta.len() {
        if meta[i].lock_to_default {
            m |= meta[i].mask;
        }
        i += 1;
    }
    m
}

// ==================== Builder ====================

/// 可变的 Feature Gate 构造器：从 set 的默认值出发，叠加若干次解析。
///
/// 入口是 enum 上的 `Set::builder()`；多次 [`try_parse`](Self::try_parse) 层层叠加，
/// 后一层覆盖前一层，同一层内最后一对生效。
pub struct FeatureGateBuilder<S: FeatureSet> {
    bits: u64,
    _marker: PhantomData<fn() -> S>,
}

impl<S: FeatureSet> FeatureGateBuilder<S> {
    /// 从 set 的默认值出发；[`FeatureGate::DEFAULT`] 的可变版本。
    pub const fn new() -> Self {
        Self {
            bits: S::DEFAULT_BITS,
            _marker: PhantomData,
        }
    }

    /// 解析 `--feature-gates=Name1=true,Name2=false`（原地）。
    ///
    /// - **零堆分配**：只用两个 `u64` 寄存器累积
    /// - **原子**：任何校验失败时 `self.bits` 完全不变
    /// - **last-write-wins**：同名 Feature 多次出现，最后一次生效
    ///
    /// # Errors
    ///
    /// 格式非法、未知 Feature 或覆盖锁定 Feature 时返回 [`Error`]，且 `self` 保持不变。
    pub fn try_parse(&mut self, raw: &str) -> Result<(), Error> {
        let mut touched: u64 = 0;
        let mut set_bits: u64 = 0;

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

            touched |= meta.mask;
            if value {
                set_bits |= meta.mask;
            } else {
                set_bits &= !meta.mask;
            }
        }

        self.bits = (self.bits & !touched) | set_bits;
        Ok(())
    }

    /// 冻结为 [`FeatureGate`]（`Copy`，与 `u64` 同布局）。
    ///
    /// `Option<&str>` 来源（如 clap 的 `Option<String>`）在调用点展开即可：
    /// `if let Some(raw) = raw { builder.try_parse(raw)?; }`。
    #[must_use = "the builder is only useful after `build`"]
    #[inline]
    pub fn build(self) -> FeatureGate<S> {
        FeatureGate {
            bits: self.bits,
            _marker: PhantomData,
        }
    }
}

impl<S: FeatureSet> Default for FeatureGateBuilder<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: FeatureSet> fmt::Debug for FeatureGateBuilder<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeatureGateBuilder")
            .field("bits", &self.bits)
            .finish()
    }
}

// ==================== Frozen Gate ====================

/// 属于某个 set 的位掩码，供 [`FeatureGate::any_enabled`] / [`FeatureGate::all_enabled`] 使用。
///
/// 只能由该 set 自己的 Feature 组合而成（[`Mask::of`]、[`Mask::NONE`]、[`Mask::ALL`]、`|`），
/// 所以批量查询不可能读到 set 之外的位。`#[repr(transparent)]` 的 `u64`，与手写位运算同成本。
#[repr(transparent)]
pub struct Mask<S: FeatureSet> {
    bits: u64,
    _marker: PhantomData<fn() -> S>,
}

impl<S: FeatureSet> Mask<S> {
    /// 空掩码：对任何 gate，`any_enabled` 为 `false`，`all_enabled` 为 `true`。
    pub const NONE: Self = Mask {
        bits: 0,
        _marker: PhantomData,
    };

    /// set 中全部 Feature 的掩码。
    pub const ALL: Self = Mask {
        bits: compute_all_masks(S::META),
        _marker: PhantomData,
    };

    /// 单个 Feature 的掩码。
    #[must_use]
    #[inline]
    pub fn of(feature: S) -> Self {
        Mask {
            bits: feature.mask(),
            _marker: PhantomData,
        }
    }

    /// 掩码的裸位（只含 set 内已声明的位）。
    #[inline(always)]
    pub const fn bits(&self) -> u64 {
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
            bits: self.bits | rhs.bits,
            _marker: PhantomData,
        }
    }
}

impl<S: FeatureSet> std::ops::BitOrAssign for Mask<S> {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.bits |= rhs.bits;
    }
}

impl<S: FeatureSet> fmt::Debug for Mask<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mask({:#b})", self.bits)
    }
}

/// 冻结后的 Feature Gate。
///
/// `#[repr(transparent)]` — 与 `u64` 完全同布局。`PhantomData<fn() -> S>`
/// 保证 auto traits（`Send`/`Sync`/`Unpin`）无条件满足，`Clone`/`Copy`
/// 手动实现后无需 `S: Copy`。
///
/// # 不变量
///
/// 存储位里每个锁定位都等于它的默认值。只有两个构造点，各自保证这一点：
/// [`FeatureGateBuilder::try_parse`] 拒绝覆盖锁定项，[`FeatureGate::from_bits`]
/// 把锁定位归一化。因此**所有查询都是对存储位的纯位测试**，彼此必然一致，
/// 单次查询没有任何额外开销。
#[repr(transparent)]
pub struct FeatureGate<S: FeatureSet> {
    bits: u64,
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
    /// 编译期默认 gate。
    pub const DEFAULT: Self = FeatureGate {
        bits: S::DEFAULT_BITS,
        _marker: PhantomData,
    };

    /// 从字符串解析并构建；也是 clap `value_parser` 的直接入口——clap 接受任何
    /// `fn(&str) -> Result<T, E>`（`E: Into<Box<dyn Error>>`），校验在参数解析阶段完成，
    /// 失败时用 [`Error`] 的 `Display` 报错。
    ///
    /// ```
    /// use clap::Parser;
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
    /// #[derive(Parser, Debug)]
    /// struct Args {
    ///     #[arg(long, value_parser = FeatureGate::<AppFeatures>::parse)]
    ///     feature_gates: Option<FeatureGate<AppFeatures>>,
    /// }
    ///
    /// let args = Args::parse_from(["app", "--feature-gates=CompactHashCheck=true"]);
    /// let gate = args.feature_gates.unwrap_or_default();
    /// assert!(gate.is_enabled(AppFeatures::CompactHashCheck));
    /// assert!(gate.is_enabled(AppFeatures::LeaseCheckpoint)); // 默认开启，未被覆盖
    ///
    /// // 未知 Feature：clap 用 `Error::Display` 报错并列出已知项
    /// let err = Args::try_parse_from(["app", "--feature-gates=Nope=true"]).unwrap_err();
    /// assert!(err.to_string().contains("unknown feature: Nope"));
    /// ```
    ///
    /// # Errors
    ///
    /// 同 [`FeatureGateBuilder::try_parse`]。
    pub fn parse(raw: &str) -> Result<Self, Error> {
        let mut builder = FeatureGateBuilder::<S>::new();
        builder.try_parse(raw)?;
        Ok(builder.build())
    }

    /// 用裸 bitset 构造，并把锁定位归一化为各自的默认值——这是不变量的第二个构造点。
    ///
    /// 超出 set 已声明范围的位原样保留（[`FeatureGate::bits`] 会返回它们），
    /// 但 [`Mask`] 只能由已声明的 Feature 组成，所以没有任何查询会读到它们。
    #[inline(always)]
    pub const fn from_bits(bits: u64) -> Self {
        FeatureGate {
            bits: (bits & !S::LOCKED_MASK) | S::LOCKED_ON_BITS,
            _marker: PhantomData,
        }
    }

    /// 位集。因为不变量已成立，它同时就是生效值；`from_bits(bits())` 幂等。
    #[inline(always)]
    pub const fn bits(&self) -> u64 {
        self.bits
    }

    /// 单 Feature 查询：编译为一次位测试。传入常量变体（`Set::X`）时掩码在编译期折叠成立即数。
    #[inline(always)]
    #[must_use]
    pub fn is_enabled(&self, feature: S) -> bool {
        (self.bits & feature.mask()) != 0
    }

    /// 按名字查询（编译期哈希索引）；未知名字返回 `None`。
    pub fn is_enabled_named(&self, name: &str) -> Option<bool> {
        S::lookup(name).map(|m| (self.bits & m.mask) != 0)
    }

    /// `mask` 中任一位为 1 即为 `true`，编译为一次位测试。
    #[inline(always)]
    #[must_use]
    pub const fn any_enabled(&self, mask: Mask<S>) -> bool {
        (self.bits & mask.bits) != 0
    }

    /// `mask` 中所有位均为 1 才为 `true`，编译为一次位测试。
    #[inline(always)]
    #[must_use]
    pub const fn all_enabled(&self, mask: Mask<S>) -> bool {
        (self.bits & mask.bits) == mask.bits
    }

    /// 遍历全部 Feature 与当前生效值（锁定项恒为默认值），顺序即声明顺序。
    pub fn known_features(&self) -> impl Iterator<Item = (S, bool)> + '_ {
        S::ALL
            .iter()
            .map(move |f| (*f, (self.bits & f.mask()) != 0))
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
            f.write_str(if self.bits & meta.mask != 0 {
                ": true"
            } else {
                ": false"
            })?;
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
        // 探测窗口随数量自适应，夹在 [8, 256]。
        for (n, slots) in [
            (0, 8),
            (1, 8),
            (2, 8),
            (3, 16),
            (16, 64),
            (33, 256),
            (64, 256),
        ] {
            assert_eq!(index_slot_count(n), slots, "n = {n}");
        }
    }

    #[test]
    fn hash_spreads_suffix_only_names() {
        // 64 个只差尾部的名字，首页冲突总量必须有界。
        // 均匀哈希的期望值：256 · (1 − (255/256)^64) ≈ 56.6；留 4 的余量。
        let mask = index_slot_count(64) - 1;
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
}
