// README 即 crate 文档：rustdoc 把它当作根页渲染，其中的 Rust 代码块都是 doctest，
// 与 `cargo test --doc` 一起跑，文档不可能和接口漂移。
#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fmt;
use std::marker::PhantomData;

#[doc(hidden)]
pub use paste;

// ==================== 公共类型 ====================

/// Feature 的生命周期阶段（对齐 etcd / Kubernetes 的 `alpha/beta/ga/deprecated`）。
///
/// 生命周期：Alpha → Beta → GA（锁定）→ 从 set 中删除。删除后名字成为未知 Feature，
/// 解析报 [`Error::UnknownFeature`]，与 etcd / Kubernetes 移除 gate 后的行为一致。
///
/// 阶段决定默认值与锁定，在 [`feature_set!`] 展开时生效、没有单独的开关：`Alpha` 默认关、
/// `Beta` 默认开、`GA` 恒为开启且锁定——不写默认值就取这里的值；`Deprecated` 自动锁定，
/// 默认值必须声明（已 GA 的为 `true`，已移除的为 `false`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// 实验特性，默认关闭，可自由开关。
    Alpha,
    /// 预发布特性，默认开启，可自由开关。
    Beta,
    /// 正式特性：恒为开启、不可关闭——自动锁定。
    GA,
    /// 已废弃：开关不再使用、只为兼容保留名字——自动锁定；默认值必须声明（已 GA 的为 `true`，
    /// 已移除的为 `false`）。
    Deprecated,
}

/// 密封标记：只有 [`feature_set!`] 能实现 [`Feature`] / [`FeatureSet`]，
/// 因此宏展开出的每条不变量（数量、重名、常量与 `META` 一致）对全部实现成立。
#[doc(hidden)]
pub mod __sealed {
    /// 密封 trait；下游不应也无法实现。
    pub trait Sealed {}
}

/// 单个 Feature 的编译期元数据。由 [`feature_set!`] 为每个 Feature 生成零大小类型并实现。
///
/// 已密封：常量全部按名派生自所属 set 的 [`FeatureSet::META`]，不可能与它漂移。
pub trait Feature: __sealed::Sealed {
    /// 该 Feature 在 bitset 中占据的位（`1 << 声明顺序`）。
    const MASK: u64;
    /// Feature 名，即 `--feature-gates` 中使用的标识符。
    const NAME: &'static str;
    /// 默认值；不写时取阶段的默认（Alpha `false`，Beta / GA `true`）。
    const DEFAULT: bool;
    /// 生命周期阶段。
    const STAGE: Stage;
    /// 为 `true` 时锁定为 [`Feature::DEFAULT`]，任何试图覆盖它的解析都会失败。
    /// 由阶段决定：`GA` / `Deprecated` 恒为 `true`。
    const LOCK_TO_DEFAULT: bool;
    /// 进入当前阶段的服务版本（`#[since = "…"]`）；未声明为 `None`。纯元数据。
    const SINCE: Option<&'static str>;
}

/// 把一个 [`Feature`] 绑定到它所属的 set：只有 `feature_set!` 在 `S` 里声明的 Feature
/// 才实现 `FeatureOf<S>`。[`FeatureGate::is_enabled`] 以它为界，于是拿另一个 set 的
/// Feature 来查询是编译错误，而不是静默读到本 gate 从未定义的位。
pub trait FeatureOf<S: FeatureSet>: Feature {}

/// Feature set trait。由 [`feature_set!`] 宏自动实现；已密封。
///
/// 实现者只需提供 [`FeatureSet::META`]；其余位掩码都从它派生。
///
/// `'static` 约束保证 `FeatureGate<S>` 满足 clap 的 `'static` 要求。
pub trait FeatureSet: __sealed::Sealed + 'static {
    /// 全部 Feature 的元数据，下标即位序号。
    const META: &'static [Meta];
    /// 由各 [`Meta::default`] 汇总的默认 bitset。
    const DEFAULT_BITS: u64 = compute_default_bits(Self::META);
    /// 所有锁定 Feature 的位掩码。
    const LOCKED_MASK: u64 = compute_locked_mask(Self::META);
    /// 锁定且默认开启的位；[`FeatureGate::from_bits`] 归一化时无条件生效。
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

/// 单个 Feature 的静态元数据。
///
/// `#[non_exhaustive]`：以后加元数据字段不是破坏性变更。`feature_set!` 在下游 crate 展开时
/// 经隐藏的 `__meta` 构造它，下游自己没有理由构造。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Meta {
    /// Feature 名。
    pub name: &'static str,
    /// 该 Feature 的位掩码。
    pub mask: u64,
    /// 默认值；不写时取阶段的默认（Alpha `false`，Beta / GA `true`）。
    pub default: bool,
    /// 生命周期阶段。
    pub stage: Stage,
    /// 是否锁定为默认值；由阶段决定（`GA` / `Deprecated` 为 `true`）。
    pub lock_to_default: bool,
    /// 进入当前阶段的服务版本（`#[since = "…"]`）；未声明为 `None`。纯元数据，不影响解析与查询。
    pub since: Option<&'static str>,
}

/// [`FeatureGate::known_features`] 的迭代项：一行 [`Meta`] 加上它的当前生效值
/// （锁定项恒为默认值）。新增元数据字段只落在 [`Meta`] 一处。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct FeatureInfo {
    /// 该 Feature 的静态元数据：名字、位、默认值、阶段、是否锁定。
    pub meta: &'static Meta,
    /// 当前生效值。
    pub current: bool,
}

/// 解析 `--feature-gates` 时的错误。
///
/// `#[non_exhaustive]`（枚举与各变体）：下游 `match` 需要通配分支；变体只能由解析失败产生，
/// 以后加变体或字段都不是破坏性变更。
///
/// ```compile_fail,E0004
/// use feature_gates::{Error, FeatureGate, feature_set};
/// # fn main() {
/// feature_set! { pub struct S; A => (Alpha), }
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
                write!(f, "未知的 feature: {name}。已知: {}", known.join(", "))
            }
            Error::InvalidFormat { raw, reason } => {
                write!(f, "格式错误: {raw}（{reason}）")
            }
            Error::LockedFeature {
                name,
                default,
                requested,
            } => write!(
                f,
                "feature {name} 已锁定为默认值 {default}，不能设为 {requested}"
            ),
        }
    }
}

impl std::error::Error for Error {}

// ==================== 编译期工具 ====================

#[doc(hidden)]
pub const fn __str_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[doc(hidden)]
pub const fn __check_feature_names(names: &[&str], reserved: &[&str]) -> bool {
    let mut i = 0;
    while i < names.len() {
        let mut j = 0;
        while j < reserved.len() {
            if __str_eq(names[i], reserved[j]) {
                return false;
            }
            j += 1;
        }
        let mut j = i + 1;
        while j < names.len() {
            if __str_eq(names[i], names[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

/// 阶段决定锁定：`GA` / `Deprecated` 的开关不再使用，恒为锁定（宏展开用）。
#[doc(hidden)]
pub const fn __stage_locked(stage: Stage) -> bool {
    matches!(stage, Stage::GA | Stage::Deprecated)
}

/// 宏展开用：`Meta` 是 `#[non_exhaustive]` 的，下游 crate 里的 `feature_set!` 只能经它构造。
#[doc(hidden)]
pub const fn __meta(
    name: &'static str,
    mask: u64,
    default: bool,
    stage: Stage,
    lock_to_default: bool,
    since: Option<&'static str>,
) -> Meta {
    Meta {
        name,
        mask,
        default,
        stage,
        lock_to_default,
        since,
    }
}

/// 阶段决定默认值（宏展开用）：不写默认值时 `Alpha` 为 `false`、`Beta` / `GA` 为 `true`；
/// 显式写时 `Alpha` / `Beta` 可以偏离，`GA` 写 `false` 即编译失败；`Deprecated` 必须声明默认值。
#[doc(hidden)]
pub const fn __resolve_default(stage: Stage, explicit: Option<bool>) -> bool {
    match (stage, explicit) {
        (Stage::GA, Some(false)) => {
            panic!("feature_set!: GA 的 Feature 恒为开启，不能声明默认值 false")
        }
        (_, Some(default)) => default,
        (Stage::Alpha, None) => false,
        (Stage::Beta | Stage::GA, None) => true,
        (Stage::Deprecated, None) => panic!(
            "feature_set!: Deprecated 的 Feature 必须声明默认值（已 GA 的为 true，已移除的为 false）"
        ),
    }
}

/// `name` 在 `meta` 中的下标；不存在即编译失败（宏生成的 `META` 必然包含它）。
#[doc(hidden)]
pub const fn __meta_index(meta: &[Meta], name: &str) -> usize {
    let mut i = 0;
    while i < meta.len() {
        if __str_eq(meta[i].name, name) {
            return i;
        }
        i += 1;
    }
    panic!("feature_set!: internal error, Feature 不在自己的 META 里")
}

/// 从 `meta` 中按名取位掩码（宏展开用，const 上下文）。
#[doc(hidden)]
pub const fn __mask_of(meta: &[Meta], name: &str) -> u64 {
    meta[__meta_index(meta, name)].mask
}

/// 从 `meta` 中按名取默认值（宏展开用，const 上下文）。
#[doc(hidden)]
pub const fn __default_of(meta: &[Meta], name: &str) -> bool {
    meta[__meta_index(meta, name)].default
}

/// 从 `meta` 中按名取生命周期阶段（宏展开用，const 上下文）。
#[doc(hidden)]
pub const fn __stage_of(meta: &[Meta], name: &str) -> Stage {
    meta[__meta_index(meta, name)].stage
}

/// 从 `meta` 中按名取锁定标记（宏展开用，const 上下文）。
#[doc(hidden)]
pub const fn __locked_of(meta: &[Meta], name: &str) -> bool {
    meta[__meta_index(meta, name)].lock_to_default
}

/// 从 `meta` 中按名取起始版本（宏展开用，const 上下文）。
#[doc(hidden)]
pub const fn __since_of(meta: &[Meta], name: &str) -> Option<&'static str> {
    meta[__meta_index(meta, name)].since
}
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

/// 可变的 Feature Gate 构造器：从 [`FeatureSet::DEFAULT_BITS`] 出发，叠加若干次解析。
pub struct FeatureGateBuilder<S: FeatureSet> {
    bits: u64,
    _marker: PhantomData<fn() -> S>,
}

impl<S: FeatureSet> FeatureGateBuilder<S> {
    #[doc(hidden)]
    #[inline]
    pub fn new() -> Self {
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
                return Err(cold_invalid_format(pair.trim(), "缺少 '='"));
            };
            let name_str = trim(name_str);
            if name_str.is_empty() {
                return Err(cold_invalid_format(pair.trim(), "缺少 feature 名"));
            }
            let value = match trim(val_str) {
                "true" => true,
                "false" => false,
                _ => return Err(cold_invalid_format(pair.trim(), "值必须是 true 或 false")),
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
    #[must_use = "build 后的 gate 才有用"]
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
/// 所以批量查询不可能读到 set 之外的位。`#[repr(transparent)]` 的 `u64`，与手写
/// `A::MASK | B::MASK` 同成本。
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
    pub const fn of<F: FeatureOf<S>>() -> Self {
        Mask {
            bits: F::MASK,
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
    /// 编译期默认 gate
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
    /// use feature_gates::{FeatureGate, feature_set};
    ///
    /// feature_set! {
    ///     pub struct AppFeatures;
    ///     CompactHashCheck => (Alpha, false),
    ///     LeaseCheckpoint => (Beta, true),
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
    /// assert!(gate.compact_hash_check());
    /// assert!(gate.lease_checkpoint()); // 默认开启，未被覆盖
    ///
    /// // 未知 Feature：clap 用 `Error::Display` 报错并列出已知项
    /// let err = Args::try_parse_from(["app", "--feature-gates=Nope=true"]).unwrap_err();
    /// assert!(err.to_string().contains("未知的 feature: Nope"));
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
    /// 超出 [`FeatureSet::META`] 的位原样保留（[`FeatureGate::bits`] 会返回它们），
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

    /// 编译期分派的单 Feature 查询，编译为一次位测试。
    ///
    /// `F` 必须属于本 gate 的 set（[`FeatureOf`]）；锁定项的位已由构造点保证等于默认值。
    #[inline(always)]
    #[must_use]
    pub const fn is_enabled<F: FeatureOf<S>>(&self) -> bool {
        (self.bits & F::MASK) != 0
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

    /// 遍历全部 Feature 的 [`Meta`] 与当前生效值（锁定项恒为默认值）。
    pub fn known_features(&self) -> impl Iterator<Item = FeatureInfo> + '_ {
        S::META.iter().map(move |meta| FeatureInfo {
            meta,
            current: (self.bits & meta.mask) != 0,
        })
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
        for info in self.known_features() {
            if !first {
                f.write_str(", ")?;
            }
            first = false;
            f.write_str(info.meta.name)?;
            f.write_str(if info.current { ": true" } else { ": false" })?;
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

// ==================== 宏 ====================

#[doc(hidden)]
#[macro_export]
macro_rules! __or_none {
    ($v:expr) => {
        Some($v)
    };
    () => {
        None
    };
}

/// 声明一个 Feature set：生成每个 Feature 的零大小类型 + [`Feature`] 实现、
/// set 类型本身 + [`FeatureSet`] 实现，以及 `FeatureGate<Set>` 上的
/// snake_case 访问器扩展 trait `<Set>Ext`。
///
/// ```
/// use feature_gates::{feature_set, Feature};
///
/// feature_set! {
///     /// 应用级 Feature。
///     pub struct AppFeatures;
///     CompactHashCheck => (Alpha),
///     /// 进入 Beta 的服务版本，只进元数据。
///     #[since = "1.4.0"]
///     LeaseCheckpoint => (Beta),
///     TxnModeWriteWithSharedBuffer => (GA),
///     LegacyV1 => (Deprecated, false),
/// }
///
/// let mut builder = AppFeatures::builder();
/// builder.try_parse("CompactHashCheck=true")?;
/// let gate = builder.build();
/// assert!(gate.compact_hash_check());
/// assert!(gate.lease_checkpoint());
/// assert_eq!(LeaseCheckpoint::SINCE, Some("1.4.0"));
/// assert!(gate.txn_mode_write_with_shared_buffer()); // GA：恒为开启且锁定
/// assert!(!gate.legacy_v1()); // Deprecated：自动锁定为默认值
/// assert_eq!(AppFeatures::META.len(), 4);
/// # Ok::<(), feature_gates::Error>(())
/// ```
///
/// 语法：`Name => (Stage)`，需要时再写第二个元素：`Name => (Stage, default)`。阶段决定默认值
/// 与锁定，没有单独的 `lock` 开关：`Alpha` 默认关、`Beta` 默认开、`GA` 恒为开启且锁定——这三种
/// 不写默认值就取阶段的值；`Deprecated` 自动锁定，默认值必须声明（已 GA 的 `true`，已移除的 `false`）。
///
/// Feature 上可写 doc 注释，以及可选的 `#[since = "1.4.0"]`：进入当前阶段的服务版本，只进元数据
/// （[`Meta::since`]、[`Feature::SINCE`]），不影响解析与查询。属性顺序固定：doc 注释在前。
///
/// 约束（违反即编译失败）：
///
/// - Feature 数量 ≤ 64
/// - Feature 名互不重复，且 snake_case 后不与 `FeatureGate` 固有方法名冲突
///
/// 这些保证由宏展开出的 `const` 断言拦下（`E0080`）。下面的 compile_fail doctest
/// 就是它们的测试面：`cargo test --doc` 会逐条验证。
///
/// Feature 数量超过 64：
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! {
///     pub struct TooMany;
///     F00 => (Alpha, false), F01 => (Alpha, false), F02 => (Alpha, false),
///     F03 => (Alpha, false), F04 => (Alpha, false), F05 => (Alpha, false),
///     F06 => (Alpha, false), F07 => (Alpha, false), F08 => (Alpha, false),
///     F09 => (Alpha, false), F10 => (Alpha, false), F11 => (Alpha, false),
///     F12 => (Alpha, false), F13 => (Alpha, false), F14 => (Alpha, false),
///     F15 => (Alpha, false), F16 => (Alpha, false), F17 => (Alpha, false),
///     F18 => (Alpha, false), F19 => (Alpha, false), F20 => (Alpha, false),
///     F21 => (Alpha, false), F22 => (Alpha, false), F23 => (Alpha, false),
///     F24 => (Alpha, false), F25 => (Alpha, false), F26 => (Alpha, false),
///     F27 => (Alpha, false), F28 => (Alpha, false), F29 => (Alpha, false),
///     F30 => (Alpha, false), F31 => (Alpha, false), F32 => (Alpha, false),
///     F33 => (Alpha, false), F34 => (Alpha, false), F35 => (Alpha, false),
///     F36 => (Alpha, false), F37 => (Alpha, false), F38 => (Alpha, false),
///     F39 => (Alpha, false), F40 => (Alpha, false), F41 => (Alpha, false),
///     F42 => (Alpha, false), F43 => (Alpha, false), F44 => (Alpha, false),
///     F45 => (Alpha, false), F46 => (Alpha, false), F47 => (Alpha, false),
///     F48 => (Alpha, false), F49 => (Alpha, false), F50 => (Alpha, false),
///     F51 => (Alpha, false), F52 => (Alpha, false), F53 => (Alpha, false),
///     F54 => (Alpha, false), F55 => (Alpha, false), F56 => (Alpha, false),
///     F57 => (Alpha, false), F58 => (Alpha, false), F59 => (Alpha, false),
///     F60 => (Alpha, false), F61 => (Alpha, false), F62 => (Alpha, false),
///     F63 => (Alpha, false), F64 => (Alpha, false),
/// }
/// ```
///
/// 两个 Feature 的 snake_case 访问器同名：
///
/// ```compile_fail
/// use feature_gates::feature_set;
/// feature_set! {
///     pub struct Duplicated;
///     FooBar => (Alpha, false),
///     Foo_Bar => (Alpha, false),
/// }
/// ```
///
/// 锁定由阶段决定，没有手动锁定的语法：
///
/// ```compile_fail
/// use feature_gates::feature_set;
/// feature_set! { pub struct Manual; Early => (Beta, true, lock = true), }
/// ```
///
/// `GA` 恒为开启，不能声明默认值 `false`：
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Off; Stable => (GA, false), }
/// ```
///
/// `Deprecated` 必须声明默认值（已 GA 的 `true`、已移除的 `false` 推不出来）：
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Missing; Legacy => (Deprecated), }
/// ```
///
/// 访问器名与 [`FeatureGate`] 的固有方法冲突（每个保留名一条）：
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; IsEnabled => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; IsEnabledNamed => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; KnownFeatures => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; Clone => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; CloneFrom => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; Fmt => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; Default => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; FromBits => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; Bits => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; AnyEnabled => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; AllEnabled => (Alpha, false), }
/// ```
///
/// ```compile_fail,E0080
/// use feature_gates::feature_set;
/// feature_set! { pub struct Clash; Parse => (Alpha, false), }
/// ```
#[macro_export]
macro_rules! feature_set {
    (
        $(#[$set_meta:meta])*
        pub struct $set_name:ident;
        $(
            $(#[doc = $doc:literal])*
            $(#[since = $since:literal])?
            $name:ident => ($stage:ident $(, $default:expr)?)
        ),* $(,)?
    ) => {
        $crate::paste::paste! {
            #[allow(non_camel_case_types, dead_code)]
            enum [<__Idx_ $set_name>] { $($name),* }

            $(
                $(#[doc = $doc])*
                #[derive(Debug, Clone, Copy, Default)]
                pub struct $name;

                impl $crate::FeatureOf<$set_name> for $name {}

                // 每个事实只写一次：全部按名从 `META` 派生，不可能与表格漂移。
                impl $crate::Feature for $name {
                    const NAME: &'static str = stringify!($name);
                    const MASK: u64 = $crate::__mask_of(
                        <$set_name as $crate::FeatureSet>::META, Self::NAME);
                    const DEFAULT: bool = $crate::__default_of(
                        <$set_name as $crate::FeatureSet>::META, Self::NAME);
                    const STAGE: $crate::Stage = $crate::__stage_of(
                        <$set_name as $crate::FeatureSet>::META, Self::NAME);
                    const LOCK_TO_DEFAULT: bool = $crate::__locked_of(
                        <$set_name as $crate::FeatureSet>::META, Self::NAME);
                    const SINCE: Option<&'static str> = $crate::__since_of(
                        <$set_name as $crate::FeatureSet>::META, Self::NAME);
                }
            )*

            $(#[$set_meta])*
            #[derive(Debug, Clone, Copy)]
            pub struct $set_name;

            impl $crate::__sealed::Sealed for $set_name {}
            $(
                impl $crate::__sealed::Sealed for $name {}
            )*

            impl $set_name {
                pub const META: &'static [$crate::Meta] = &[
                    $(
                        $crate::__meta(
                            stringify!($name),
                            1u64 << ([<__Idx_ $set_name>]::$name as u64),
                            $crate::__resolve_default(
                                $crate::Stage::$stage,
                                $crate::__or_none!($($default)?),
                            ),
                            $crate::Stage::$stage,
                            $crate::__stage_locked($crate::Stage::$stage),
                            $crate::__or_none!($($since)?),
                        )
                    ),*
                ];

                #[must_use]
                pub fn builder() -> $crate::FeatureGateBuilder<Self> {
                    $crate::FeatureGateBuilder::<Self>::new()
                }
            }

            // 位掩码全部由 trait 的默认 body 从 `META` 派生。
            impl $crate::FeatureSet for $set_name {
                const META: &'static [$crate::Meta] = <Self>::META;
            }

            const _: () = assert!($set_name::META.len() <= 64);

            const _: () = {
                const NAMES: &[&str] = &[$(stringify!([<$name:snake>])),*];
                // `FeatureGate` 的固有方法名与 derive 产生的 trait 方法名。
                // 给 `FeatureGate` 加固有方法时必须同步这里；每个名字都有一条
                // compile_fail doctest 在本宏的文档里。
                // （`DEFAULT` 的 snake_case 是 `d_e_f_a_u_l_t`，`builder` 在 set 类型上，
                //   二者都不与访问器冲突，所以不在清单里。）
                const RESERVED: &[&str] = &[
                    "is_enabled", "is_enabled_named", "known_features",
                    "clone", "clone_from", "fmt", "default",
                    "from_bits", "bits", "any_enabled", "all_enabled", "parse",
                ];
                assert!(
                    $crate::__check_feature_names(NAMES, RESERVED),
                    "\nfeature_set! 检测到方法名冲突：请重命名冲突的 Feature。"
                );
            };

            /// [`feature_set!`] 为 `$set_name` 生成的访问器扩展 trait。
            ///
            /// 必须为 trait 而非 inherent impl：`FeatureGate` 定义在本 crate，
            /// 下游 crate 无法为它写 inherent impl（E0116）。
            #[allow(dead_code)]
            pub trait [<$set_name Ext>] {
                $(
                    #[doc = concat!("`", stringify!($name), "` 当前是否开启")]
                    #[must_use]
                    fn [<$name:snake>](&self) -> bool;
                )*
            }

            impl [<$set_name Ext>] for $crate::FeatureGate<$set_name> {
                $(
                    #[inline(always)]
                    fn [<$name:snake>](&self) -> bool {
                        self.is_enabled::<$name>()
                    }
                )*
            }
        }
    };
}

// ==================== 测试 ====================

#[cfg(test)]
mod tests {
    use super::*;

    feature_set! {
        pub struct TestFeatures;
        A => (Alpha),
        #[since = "0.3.0"]
        B => (Beta),
        C => (GA),
        D => (Deprecated, false),
        TxnModeWriteWithSharedBuffer => (Beta, true),
    }

    #[test]
    fn str_eq_const_fn() {
        assert!(__str_eq("", ""));
        assert!(__str_eq("abc", "abc"));
        assert!(!__str_eq("abc", "abd"));
        assert!(!__str_eq("abc", "ab"));
        assert!(!__str_eq("ab", "abc"));
        assert!(!__str_eq("é", "e"));
    }

    #[test]
    fn check_feature_names_rejects_reserved_and_duplicates() {
        const RESERVED: &[&str] = &["bits", "parse"];
        assert!(__check_feature_names(&[], RESERVED));
        assert!(__check_feature_names(&["a", "b"], RESERVED));
        assert!(!__check_feature_names(&["bits"], RESERVED));
        assert!(!__check_feature_names(&["a", "parse"], RESERVED));
        assert!(!__check_feature_names(&["a", "a"], RESERVED));
        assert!(!__check_feature_names(&["a", "b", "a"], RESERVED));
    }

    #[test]
    fn stage_decides_default_and_lock() {
        for stage in [Stage::GA, Stage::Deprecated] {
            assert!(__stage_locked(stage));
        }
        for stage in [Stage::Alpha, Stage::Beta] {
            assert!(!__stage_locked(stage));
        }
        // 省略默认值：取阶段的默认
        assert!(!__resolve_default(Stage::Alpha, None));
        assert!(__resolve_default(Stage::Beta, None));
        assert!(__resolve_default(Stage::GA, None));
        // 显式默认值：Alpha / Beta 可偏离阶段默认，GA 只能是 true
        assert!(__resolve_default(Stage::Alpha, Some(true)));
        assert!(!__resolve_default(Stage::Beta, Some(false)));
        assert!(__resolve_default(Stage::GA, Some(true)));
        assert!(!__resolve_default(Stage::Deprecated, Some(false)));
        // 宏层面：`(Alpha)` / `(Beta)` / `(GA)` 不写默认值，Deprecated 自动锁定
        const {
            assert!(!A::DEFAULT && !A::LOCK_TO_DEFAULT);
            assert!(B::DEFAULT && !B::LOCK_TO_DEFAULT);
            assert!(C::DEFAULT && C::LOCK_TO_DEFAULT);
            assert!(!D::DEFAULT && D::LOCK_TO_DEFAULT);
        }
        assert_eq!(A::SINCE, None);
        assert_eq!(B::SINCE, Some("0.3.0"));
    }

    #[test]
    #[should_panic(expected = "GA 的 Feature 恒为开启")]
    fn ga_default_cannot_be_false() {
        __resolve_default(Stage::GA, Some(false));
    }

    #[test]
    #[should_panic(expected = "Deprecated 的 Feature 必须声明默认值")]
    fn deprecated_default_is_required() {
        __resolve_default(Stage::Deprecated, None);
    }

    #[test]
    fn grammar_empty_input_is_noop() {
        for raw in ["", " ", ",", ",,,", " , , "] {
            let mut b = TestFeatures::builder();
            b.try_parse(raw)
                .unwrap_or_else(|e| panic!("{raw:?} 应当是 no-op，实际: {e}"));
            let gate = b.build();
            assert!(!gate.a(), "{raw:?}");
            assert!(gate.b(), "{raw:?}");
        }
    }

    #[test]
    fn grammar_whitespace_and_last_write_wins() {
        let mut b = TestFeatures::builder();
        b.try_parse("  A = true , B=false , A=false  ").unwrap();
        let gate = b.build();
        assert!(!gate.a());
        assert!(!gate.b());
    }

    #[test]
    fn grammar_error_table() {
        type Pred = fn(&Error) -> bool;
        let cases: &[(&str, Pred)] = &[
            (
                "A",
                |e| matches!(e, Error::InvalidFormat { raw, reason } if raw == "A" && *reason == "缺少 '='"),
            ),
            (
                "  A  ",
                |e| matches!(e, Error::InvalidFormat { raw, reason } if raw == "A" && *reason == "缺少 '='"),
            ),
            (
                "=true",
                |e| matches!(e, Error::InvalidFormat { raw, reason } if *reason == "缺少 feature 名"),
            ),
            (
                "A=1",
                |e| matches!(e, Error::InvalidFormat { reason, .. } if *reason == "值必须是 true 或 false"),
            ),
            (
                "A=TRUE",
                |e| matches!(e, Error::InvalidFormat { reason, .. } if *reason == "值必须是 true 或 false"),
            ),
            (
                "A=true=1",
                |e| matches!(e, Error::InvalidFormat { reason, .. } if *reason == "值必须是 true 或 false"),
            ),
            (
                "Nope=true",
                |e| matches!(e, Error::UnknownFeature { name, known } if name == "Nope" && known.len() == 5),
            ),
            ("C=false", |e| {
                matches!(e, Error::LockedFeature { name, default, requested }
                    if *name == "C" && *default && !*requested)
            }),
            ("D=true", |e| {
                matches!(e, Error::LockedFeature { name, default, requested }
                    if *name == "D" && !*default && *requested)
            }),
        ];
        for (raw, pred) in cases {
            let err = TestFeatures::builder().try_parse(raw).expect_err(raw);
            assert!(pred(&err), "{raw:?} -> {err:?}");
        }
    }

    #[test]
    fn feature_consts_derive_from_meta() {
        type Row = (&'static str, u64, bool, Stage, bool, Option<&'static str>);
        let rows: &[Row] = &[
            (
                A::NAME,
                A::MASK,
                A::DEFAULT,
                A::STAGE,
                A::LOCK_TO_DEFAULT,
                A::SINCE,
            ),
            (
                B::NAME,
                B::MASK,
                B::DEFAULT,
                B::STAGE,
                B::LOCK_TO_DEFAULT,
                B::SINCE,
            ),
            (
                C::NAME,
                C::MASK,
                C::DEFAULT,
                C::STAGE,
                C::LOCK_TO_DEFAULT,
                C::SINCE,
            ),
            (
                D::NAME,
                D::MASK,
                D::DEFAULT,
                D::STAGE,
                D::LOCK_TO_DEFAULT,
                D::SINCE,
            ),
            (
                TxnModeWriteWithSharedBuffer::NAME,
                TxnModeWriteWithSharedBuffer::MASK,
                TxnModeWriteWithSharedBuffer::DEFAULT,
                TxnModeWriteWithSharedBuffer::STAGE,
                TxnModeWriteWithSharedBuffer::LOCK_TO_DEFAULT,
                TxnModeWriteWithSharedBuffer::SINCE,
            ),
        ];
        assert_eq!(rows.len(), TestFeatures::META.len());
        for (name, mask, default, stage, locked, since) in rows {
            let meta = TestFeatures::META
                .iter()
                .find(|m| m.name == *name)
                .unwrap_or_else(|| panic!("{name} 不在 META 里"));
            assert_eq!(meta.mask, *mask, "{name}");
            assert_eq!(meta.default, *default, "{name}");
            assert_eq!(meta.stage, *stage, "{name}");
            assert_eq!(meta.lock_to_default, *locked, "{name}");
            assert_eq!(meta.since, *since, "{name}");
        }
        // 声明顺序即位序号。
        for (i, meta) in TestFeatures::META.iter().enumerate() {
            assert_eq!(meta.mask, 1u64 << i, "{}", meta.name);
        }
    }

    #[test]
    fn meta_index_is_by_name() {
        assert_eq!(__meta_index(TestFeatures::META, "B"), 1);
        assert_eq!(
            __meta_index(
                &[Meta {
                    name: "x",
                    mask: 1,
                    default: false,
                    stage: Stage::Alpha,
                    lock_to_default: false,
                    since: None
                }],
                "x"
            ),
            0
        );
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
        assert_auto_traits::<FeatureGateBuilder<TestFeatures>>();
    }

    #[test]
    fn defaults() {
        let gate = TestFeatures::builder().build();
        assert!(!gate.a());
        assert!(gate.b());
        assert!(gate.c());
        assert!(!gate.d());
        // 覆盖 paste 的 snake_case 转换与 `is_enabled::<F>()` 泛型路径
        assert!(gate.txn_mode_write_with_shared_buffer());
        assert!(gate.is_enabled::<TxnModeWriteWithSharedBuffer>());
    }

    #[test]
    fn parse_basic() {
        let gate = FeatureGate::<TestFeatures>::parse("A=true,B=false").unwrap();
        assert!(gate.a());
        assert!(!gate.b());
    }

    #[test]
    fn feature_gate_parse_direct() {
        let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
        assert!(gate.a());
    }

    #[test]
    fn layers_compose_last_write_wins() {
        // 多层来源：后一层覆盖前一层，同一层内最后一对生效
        let mut b = TestFeatures::builder();
        b.try_parse("A=true,B=true").unwrap();
        b.try_parse("A=false,B=true,A=true").unwrap();
        let gate = b.build();
        assert!(gate.a());
        assert!(gate.b());
    }

    #[test]
    fn parse_atomic_on_error() {
        let mut b = TestFeatures::builder();
        assert!(b.try_parse("B=false,Nope=true").is_err());
        assert!(b.build().b());
    }

    #[test]
    fn parse_locked_rejected() {
        assert!(FeatureGate::<TestFeatures>::parse("C=false").is_err());
        assert!(FeatureGate::<TestFeatures>::parse("C=true").is_ok());
    }

    #[test]
    fn copy_semantics() {
        let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
        let gate2 = gate;
        assert!(gate.a());
        assert!(gate2.a());
    }

    #[test]
    fn batch_query_api() {
        let mut b = TestFeatures::builder();
        b.try_parse("A=true,B=false").unwrap();
        let gate = b.build();
        type M = Mask<TestFeatures>;
        let ab = M::of::<A>() | M::of::<B>();
        assert!(gate.any_enabled(ab));
        assert!(!gate.all_enabled(ab));
        assert!(gate.all_enabled(M::of::<A>()));
        assert!(!gate.any_enabled(M::NONE));
        assert!(gate.all_enabled(M::NONE));
        assert_eq!(M::of::<A>().bits(), A::MASK);
        let union = TestFeatures::META.iter().fold(0u64, |acc, m| acc | m.mask);
        assert_eq!(M::ALL.bits(), union);
    }

    #[test]
    fn from_bits_normalizes_locked_bits() {
        // 锁定项 C(true) / D(false)：无论输入位如何，构造后都等于默认值。
        let inputs = [0u64, u64::MAX, 0b1010, u64::MAX ^ (C::MASK | D::MASK)];
        for raw in inputs {
            let gate = FeatureGate::<TestFeatures>::from_bits(raw);
            assert!(gate.c(), "{raw:#b}");
            assert!(!gate.d(), "{raw:#b}");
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
        // `META` 之外的位原样保留，且没有任何查询会读到它们。
        let gate = FeatureGate::<TestFeatures>::from_bits(1 << 63);
        assert!(gate.bits() & (1 << 63) != 0);
        let unlocked = Mask::<TestFeatures>::of::<A>()
            | Mask::of::<B>()
            | Mask::of::<TxnModeWriteWithSharedBuffer>();
        assert!(!gate.any_enabled(unlocked));
        assert_eq!(
            gate.known_features().filter(|i| i.current).count(),
            1,
            "只有锁定项 C 开启"
        );
    }

    #[test]
    fn every_query_path_agrees() {
        // 不变量：所有查询都是对存储位的位测试，所以对任意输入、每个 Feature，
        // 名字路径、遍历路径、批量路径与锁定规则全部一致。
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..256 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let gate = FeatureGate::<TestFeatures>::from_bits(seed);
            for info in gate.known_features() {
                let m = info.meta;
                let name = m.name;
                assert_eq!(gate.is_enabled_named(name), Some(info.current), "{name}");
                let single = Mask::<TestFeatures> {
                    bits: m.mask,
                    _marker: PhantomData,
                };
                assert_eq!(gate.any_enabled(single), info.current, "{name}");
                assert_eq!(gate.all_enabled(single), info.current, "{name}");
                if m.lock_to_default {
                    assert_eq!(info.current, m.default, "{name}");
                }
            }
        }
        let all_on = FeatureGate::<TestFeatures>::from_bits(u64::MAX);
        assert!(all_on.is_enabled::<A>() && all_on.is_enabled::<B>());
        assert!(all_on.is_enabled::<C>() && !all_on.is_enabled::<D>());
        assert!(all_on.is_enabled::<TxnModeWriteWithSharedBuffer>());
    }

    #[test]
    fn is_enabled_is_const_fn() {
        const GATE: FeatureGate<TestFeatures> = FeatureGate::<TestFeatures>::DEFAULT;
        const A_DEFAULT: bool = GATE.is_enabled::<A>();
        const B_DEFAULT: bool = GATE.is_enabled::<B>();
        const C_DEFAULT: bool = GATE.is_enabled::<C>();
        const FROM_BITS: FeatureGate<TestFeatures> = FeatureGate::<TestFeatures>::from_bits(0);
        const C_FORCED_OFF: bool = FROM_BITS.is_enabled::<C>();
        let (a, b, c) = std::hint::black_box((A_DEFAULT, B_DEFAULT, C_DEFAULT));
        assert!(!a && b && c);
        assert!(
            std::hint::black_box(C_FORCED_OFF),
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
        let mask = index_slot_count(64) - 1;
        let mut homes: Vec<usize> = (0..64)
            .map(|i| (hash_name(format!("F{i:02}").as_bytes()) as usize) & mask)
            .collect();
        homes.sort_unstable();
        homes.dedup();
        let distinct = homes.len();
        // 均匀哈希的期望值：256 · (1 − (255/256)^64) ≈ 56.6；留 4 的余量。
        assert!(distinct >= 52, "64 个名字只落到 {distinct} 个首页槽");
        // 探测窗口随数量自适应，夹在 [8, 256]。
        assert_eq!(index_slot_count(0), 8);
        assert_eq!(index_slot_count(1), 8);
        assert_eq!(index_slot_count(2), 8);
        assert_eq!(index_slot_count(3), 16);
        assert_eq!(index_slot_count(16), 64);
        assert_eq!(index_slot_count(33), 256);
        assert_eq!(index_slot_count(64), 256);
    }

    feature_set! {
        pub struct Tiny;
        Only => (GA),
    }

    feature_set! {
        pub struct Empty;
    }

    #[test]
    fn edge_one_feature() {
        assert_eq!(Tiny::META.len(), 1);
        let gate = Tiny::builder().build();
        assert!(gate.only());
        let mut b = Tiny::builder();
        b.try_parse("Only=true").unwrap();
        assert!(b.try_parse("Only=false").is_err());
        assert_eq!(Tiny::lookup("Only").unwrap().name, "Only");
        assert!(Tiny::lookup("Nope").is_none());
        assert_eq!(Mask::<Tiny>::ALL.bits(), Only::MASK);
        assert_eq!(index_slot_count(Tiny::META.len()), 8);
    }

    #[test]
    fn edge_zero_features() {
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
    fn debug_readable() {
        let gate = FeatureGate::<TestFeatures>::parse("A=true").unwrap();
        let s = format!("{gate:?}");
        assert!(s.contains("A: true"));
        assert!(s.contains("C: true"));
    }

    #[test]
    fn default_impl() {
        let gate: FeatureGate<TestFeatures> = Default::default();
        assert!(!gate.a());
        assert!(gate.b());
    }

    #[test]
    fn error_display_lists_known_and_lock() {
        let err = FeatureGate::<TestFeatures>::parse("Nope=true").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("未知的 feature: Nope"));
        assert!(msg.contains("TxnModeWriteWithSharedBuffer"));

        let err = FeatureGate::<TestFeatures>::parse("C=false").unwrap_err();
        assert!(err.to_string().contains("已锁定为默认值 true"));

        let err = FeatureGate::<TestFeatures>::parse("A=1").unwrap_err();
        assert_eq!(err.to_string(), "格式错误: A=1（值必须是 true 或 false）");
    }
}
