//! `feature-gates` 的 `#[derive(FeatureSet)]`。
//!
//! 请通过 `feature_gates::FeatureSet` 使用，不要直接依赖本 crate：这里没有给下游的 API，也不单独
//! 承诺语义化版本。展开出的代码引用 `::feature_gates` 路径，因此对 `feature-gates` 的依赖不能改名。
//!
//! 派生到无字段的 enum 上，每个变体是一个 Feature，用 `#[stage(...)]` 声明阶段：
//!
//! ```text
//! #[derive(Debug, Clone, Copy, FeatureSet)]
//! pub enum AppFeatures {
//!     #[stage(Alpha)]
//!     CompactHashCheck,
//!     #[stage(Beta, since = "1.4.0")]
//!     LeaseCheckpoint,
//!     #[stage(GA)]
//!     TxnModeWriteWithSharedBuffer,
//!     #[stage(Deprecated, default = false)]
//!     LegacyV1,
//! }
//! ```
//!
//! `stage(...)` 的第一个 token 是阶段 `Alpha` / `Beta` / `GA` / `Deprecated`（大小写必须一致），之后
//! 可以按任意顺序写 `default = true | false` 与 `since = "版本号"`。阶段决定默认值与锁定：`Alpha`
//! 默认关、`Beta` / `GA` 默认开；`GA` 恒为开启，不能声明 `default`；`Deprecated` 已锁定，必须声明
//! `default`（已 GA 的为 `true`，已移除的为 `false`）。变体最多 256 个：按名查表的索引只有 `u16`
//! 个槽位，每个 Feature 占 4 个。
//!
//! 每个 Feature 的位序号就是声明顺序：第 i 个落在 bitset 的第 `i / 64` 个 `u64` 字的第 `i % 64` 位。
//! 生成三个 `impl`：`::feature_gates::__sealed::Sealed`、`::feature_gates::FeatureSet`（`Bits`、`META`、
//! `ALL`、`DEFAULT_BITS`、`LOCKED_MASK`、`LOCKED_ON_BITS`、`NAME_INDEX`、`bit`），以及固有方法
//! `ALL` / `name` / `stage` / `since` / `enabled_by_default`。`Debug`、`Clone`、`Copy` 等请自行 derive。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use proc_macro::TokenStream;
use proc_macro2::{Literal, Span, TokenStream as TokenStream2};
use quote::quote;
use syn::ext::IdentExt;
use syn::{DeriveInput, LitInt, parse_macro_input};

mod analyze;

use analyze::Feature;

/// bitset 的一个字：64 个 Feature 的同一位。
const WORD_BITS: usize = 64;
/// 与库里的 `LINEAR_SCAN_MAX` 一致：不超过这么多 Feature 时按名查询走线性扫描。
const LINEAR_SCAN_MAX: usize = 4;

/// 生成 `Sealed` / `FeatureSet` 实现与固有方法；`features` 必须与 `input` 的变体一一对应。
fn expand(input: &DeriveInput, features: &[Feature]) -> TokenStream2 {
    let enum_name = &input.ident;
    let meta = features
        .iter()
        .enumerate()
        .map(|(index, feature)| {
            let name = feature.name.unraw().to_string();
            let (word, shift) = position(index);
            let default = feature.default;
            let stage = feature.stage.path();
            let lock_to_default = feature.stage.is_locked();
            quote! {
                ::feature_gates::Meta { name: #name, word: #word, mask: 1u64 << #shift, default: #default, stage: #stage, lock_to_default: #lock_to_default },
            }
        })
        .collect::<TokenStream2>();
    let all = features
        .iter()
        .map(|feature| {
            let variant = &feature.name;
            quote! { Self::#variant, }
        })
        .collect::<TokenStream2>();
    let bits = features
        .iter()
        .enumerate()
        .map(|(index, feature)| {
            let variant = &feature.name;
            let (word, shift) = position(index);
            quote! { Self::#variant => ::feature_gates::Bit { word: #word, mask: 1u64 << #shift }, }
        })
        .collect::<TokenStream2>();
    let names = features
        .iter()
        .map(|feature| {
            let variant = &feature.name;
            let name = feature.name.unraw().to_string();
            quote! { Self::#variant => #name, }
        })
        .collect::<TokenStream2>();
    let stages = features
        .iter()
        .map(|feature| {
            let variant = &feature.name;
            let stage = feature.stage.path();
            quote! { Self::#variant => #stage, }
        })
        .collect::<TokenStream2>();
    let sinces = features
        .iter()
        .map(|feature| {
            let variant = &feature.name;
            match &feature.since {
                Some(since) => quote! { Self::#variant => ::core::option::Option::Some(#since), },
                None => quote! { Self::#variant => ::core::option::Option::None, },
            }
        })
        .collect::<TokenStream2>();
    let defaults = features
        .iter()
        .map(|feature| {
            let variant = &feature.name;
            let default = feature.default;
            quote! { Self::#variant => #default, }
        })
        .collect::<TokenStream2>();

    // 三组位：默认开启、锁定、锁定且默认开启。
    let default_bits = bitmask(features, |feature| feature.default);
    let locked_mask = bitmask(features, |feature| feature.stage.is_locked());
    let locked_on_bits = bitmask(features, |feature| {
        feature.stage.is_locked() && feature.default
    });
    let bits_type = bits_type(default_bits.len());
    let default_bits = bits_value(&default_bits, features.len());
    let locked_mask = bits_value(&locked_mask, features.len());
    let locked_on_bits = bits_value(&locked_on_bits, features.len());
    let slots = index_slot_count(features.len());
    // 名字索引是 inherent 常量：关联常量的类型不能依赖 `Self`。
    let lookup_body = if features.len() <= LINEAR_SCAN_MAX {
        quote! { Self::META.iter().find(|m| m.name == name) }
    } else {
        quote! {
            ::feature_gates::lookup(Self::META, &Self::__NAME_INDEX, name)
        }
    };

    quote! {
        #[automatically_derived]
        impl ::feature_gates::__sealed::Sealed for #enum_name {}

        #[automatically_derived]
        impl ::feature_gates::FeatureSet for #enum_name {
            type Bits = #bits_type;
            const META: &'static [::feature_gates::Meta] = &[#meta];
            const ALL: &'static [Self] = &[#all];
            const DEFAULT_BITS: Self::Bits = #default_bits;
            const LOCKED_MASK: Self::Bits = #locked_mask;
            const LOCKED_ON_BITS: Self::Bits = #locked_on_bits;
            #[inline]
            fn bit(self) -> ::feature_gates::Bit {
                match self {
                    #bits
                }
            }
            #[inline]
            fn lookup(name: &str) -> ::core::option::Option<&'static ::feature_gates::Meta> {
                #lookup_body
            }
        }

        #[automatically_derived]
        impl #enum_name {
            #[doc(hidden)]
            const __NAME_INDEX: ::feature_gates::NameIndex<{ #slots }> =
                ::feature_gates::build_name_index(Self::META);
            #[doc = "全部 Feature，声明顺序即位序号。"]
            pub const ALL: &'static [Self] = &[#all];
            #[doc = "`--feature-gates` 中使用的名字。"]
            pub const fn name(self) -> &'static str {
                match self {
                    #names
                }
            }
            #[doc = "生命周期阶段；阶段决定默认值与锁定。"]
            pub const fn stage(self) -> ::feature_gates::Stage {
                match self {
                    #stages
                }
            }
            #[doc = "进入当前阶段的服务版本（`since = \"…\"`）；未声明为 `None`。"]
            pub const fn since(self) -> ::core::option::Option<&'static str> {
                match self {
                    #sinces
                }
            }
            #[doc = "默认是否开启：`Alpha` 为 `false`，`Beta` / `GA` 为 `true`，`Deprecated` 取声明。"]
            pub const fn enabled_by_default(self) -> bool {
                match self {
                    #defaults
                }
            }
        }
    }
}

/// 第 `index` 个 Feature 在 bitset 里的位置：字 `index / 64` 的第 `index % 64` 位。
fn position(index: usize) -> (Literal, Literal) {
    (
        Literal::usize_unsuffixed(index / WORD_BITS),
        Literal::usize_unsuffixed(index % WORD_BITS),
    )
}

/// 满足 `set` 的 Feature 的位，按字聚合；至少一个字。
fn bitmask(features: &[Feature], set: impl Fn(&Feature) -> bool) -> Vec<u64> {
    let mut words = vec![0; features.len().div_ceil(WORD_BITS).max(1)];
    for (index, feature) in features.iter().enumerate() {
        if set(feature) {
            words[index / WORD_BITS] |= 1 << (index % WORD_BITS);
        }
    }
    words
}

/// `Self::Bits` 的类型：不超过 64 个 Feature 时是一个 `u64`，否则是 `[u64; N]`。
fn bits_type(words: usize) -> TokenStream2 {
    if words == 1 {
        quote! { u64 }
    } else {
        let words = Literal::usize_unsuffixed(words);
        quote! { [u64; #words] }
    }
}

/// 一组字的字面量：单字直接写，多字写成数组。
fn bits_value(words: &[u64], features: usize) -> TokenStream2 {
    let literals: Vec<LitInt> = words
        .iter()
        .enumerate()
        .map(|(index, bits)| word_literal(*bits, (features - index * WORD_BITS).min(WORD_BITS)))
        .collect();
    match literals.as_slice() {
        [single] => quote! { #single },
        _ => quote! { [#(#literals),*] },
    }
}

/// 一个字的字面量：全零写 `0u64`，否则写二进制并补齐到该字里的 Feature 数，便于对照 META。
fn word_literal(bits: u64, width: usize) -> LitInt {
    let repr = if bits == 0 {
        "0u64".to_owned()
    } else {
        format!("0b{bits:0width$b}u64")
    };
    LitInt::new(&repr, Span::call_site())
}

/// 名字索引的槽数，与库里的 `index_slot_count` 必须一致（库在 const 求值期断言）：
/// `next_pow2(4·n)`，夹在 `[8, 1024]`。
fn index_slot_count(features: usize) -> Literal {
    let mut count = 8;
    while count < 4 * features && count < 1024 {
        count *= 2;
    }
    Literal::usize_unsuffixed(count)
}

/// `#[derive(FeatureSet)]`：语法与生成的代码见 crate 文档。
#[proc_macro_derive(FeatureSet, attributes(stage))]
pub fn derive_feature_set(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match analyze::analyze(&input) {
        Ok(features) => expand(&input, &features).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 跑完整的 analyze + expand，返回展开文本。
    fn expansion(src: &str) -> String {
        let input = syn::parse_str::<DeriveInput>(src).unwrap();
        let features = analyze::analyze(&input).unwrap();
        expand(&input, &features).to_string()
    }

    /// 去掉全部空白。`TokenStream` 的 `Display` 空格取决于 token 间距（同一个 `&'static` 两边
    /// 可能印得不同），不是契约的一部分。
    fn flat(tokens: &str) -> String {
        tokens.split_whitespace().collect()
    }

    /// 断言展开与 `expected` 逐 token 相同。
    fn assert_expands_to(src: &str, expected: &str) {
        let actual = expansion(src);
        assert_eq!(
            flat(&actual),
            flat(expected),
            "\nactual:\n{}\nexpected:\n{}",
            readable(&actual),
            readable(expected),
        );
    }

    /// 一行一条语句，失败时好读。
    fn readable(tokens: &str) -> String {
        tokens
            .replace("{ ", "{\n")
            .replace(" } ", "\n}\n")
            .replace("; ", ";\n")
            .replace(" }", "\n}")
    }

    /// `count` 个全 Alpha 变体的 enum，第 i 个叫 `V{i}`。
    fn alpha_enum(count: usize) -> String {
        let variants = (0..count)
            .map(|i| format!("#[stage(Alpha)] V{i}"))
            .collect::<Vec<_>>()
            .join(",");
        format!("#[derive(FeatureSet)] enum E {{ {variants} }}")
    }

    /// 从 `to_string()` 的展开里原样截取片段：从 `from` 到其后第一个 `end`（含）。
    fn excerpt<'a>(expanded: &'a str, from: &str, end: &str) -> &'a str {
        let start = expanded.find(from).expect("fragment present");
        let stop = expanded[start..].find(end).expect("terminator present") + end.len();
        &expanded[start..start + stop]
    }

    /// 66 个变体：V1 是 Beta，V64 是 Beta（默认开、不锁），V65 是 GA（默认开、锁定），其余 Alpha。
    fn wide_enum() -> String {
        let mut variants: Vec<String> = (0..66).map(|i| format!("#[stage(Alpha)] V{i}")).collect();
        variants[1] = "#[stage(Beta)] V1".into();
        variants[64] = "#[stage(Beta)] V64".into();
        variants[65] = "#[stage(GA)] V65".into();
        format!("#[derive(FeatureSet)] enum E {{ {} }}", variants.join(","))
    }

    const SRC: &str = r#"
        #[derive(Debug, Clone, Copy, FeatureSet)]
        pub enum AppFeatures {
            /// doc comments and other attributes are left untouched on the enum
            #[stage(Alpha)]
            CompactHashCheck,
            #[stage(Beta, since = "1.4.0")]
            LeaseCheckpoint,
            #[stage(GA)]
            TxnModeWriteWithSharedBuffer,
            #[stage(Deprecated, default = false)]
            LegacyV1,
        }
    "#;

    /// 父代理给定的精确形状（doc 注释按 proc-macro2 的展开写成 `#[doc = "..."]`）。
    /// 位 i 对应第 i 个变体（A B C D）：B、C 默认开 → `DEFAULT_BITS = 0b0110`；C、D 锁定 →
    /// `LOCKED_MASK = 0b1100`；锁定且开只有 C（GA）→ `LOCKED_ON_BITS = 0b0100`（D 锁定为关）。
    const EXPECTED: &str = r#"
        #[automatically_derived]
        impl ::feature_gates::__sealed::Sealed for AppFeatures {}

        #[automatically_derived]
        impl ::feature_gates::FeatureSet for AppFeatures {
            type Bits = u64;
            const META: &'static [::feature_gates::Meta] = &[
                ::feature_gates::Meta { name: "CompactHashCheck", word: 0, mask: 1u64 << 0, default: false, stage: ::feature_gates::Stage::Alpha, lock_to_default: false },
                ::feature_gates::Meta { name: "LeaseCheckpoint", word: 0, mask: 1u64 << 1, default: true, stage: ::feature_gates::Stage::Beta, lock_to_default: false },
                ::feature_gates::Meta { name: "TxnModeWriteWithSharedBuffer", word: 0, mask: 1u64 << 2, default: true, stage: ::feature_gates::Stage::GA, lock_to_default: true },
                ::feature_gates::Meta { name: "LegacyV1", word: 0, mask: 1u64 << 3, default: false, stage: ::feature_gates::Stage::Deprecated, lock_to_default: true },
            ];
            const ALL: &'static [Self] = &[Self::CompactHashCheck, Self::LeaseCheckpoint, Self::TxnModeWriteWithSharedBuffer, Self::LegacyV1,];
            const DEFAULT_BITS: Self::Bits = 0b0110u64;
            const LOCKED_MASK: Self::Bits = 0b1100u64;
            const LOCKED_ON_BITS: Self::Bits = 0b0100u64;
            #[inline]
            fn bit(self) -> ::feature_gates::Bit {
                match self {
                    Self::CompactHashCheck => ::feature_gates::Bit { word: 0, mask: 1u64 << 0 },
                    Self::LeaseCheckpoint => ::feature_gates::Bit { word: 0, mask: 1u64 << 1 },
                    Self::TxnModeWriteWithSharedBuffer => ::feature_gates::Bit { word: 0, mask: 1u64 << 2 },
                    Self::LegacyV1 => ::feature_gates::Bit { word: 0, mask: 1u64 << 3 },
                }
            }
            #[inline]
            fn lookup(name: &str) -> ::core::option::Option<&'static ::feature_gates::Meta> {
                Self::META.iter().find(|m| m.name == name)
            }
        }

        #[automatically_derived]
        impl AppFeatures {
            #[doc(hidden)]
            const __NAME_INDEX: ::feature_gates::NameIndex<{ 16 }> =
                ::feature_gates::build_name_index(Self::META);
            #[doc = "全部 Feature，声明顺序即位序号。"]
            pub const ALL: &'static [Self] = &[Self::CompactHashCheck, Self::LeaseCheckpoint, Self::TxnModeWriteWithSharedBuffer, Self::LegacyV1,];
            #[doc = "`--feature-gates` 中使用的名字。"]
            pub const fn name(self) -> &'static str {
                match self {
                    Self::CompactHashCheck => "CompactHashCheck",
                    Self::LeaseCheckpoint => "LeaseCheckpoint",
                    Self::TxnModeWriteWithSharedBuffer => "TxnModeWriteWithSharedBuffer",
                    Self::LegacyV1 => "LegacyV1",
                }
            }
            #[doc = "生命周期阶段；阶段决定默认值与锁定。"]
            pub const fn stage(self) -> ::feature_gates::Stage {
                match self {
                    Self::CompactHashCheck => ::feature_gates::Stage::Alpha,
                    Self::LeaseCheckpoint => ::feature_gates::Stage::Beta,
                    Self::TxnModeWriteWithSharedBuffer => ::feature_gates::Stage::GA,
                    Self::LegacyV1 => ::feature_gates::Stage::Deprecated,
                }
            }
            #[doc = "进入当前阶段的服务版本（`since = \"…\"`）；未声明为 `None`。"]
            pub const fn since(self) -> ::core::option::Option<&'static str> {
                match self {
                    Self::CompactHashCheck => ::core::option::Option::None,
                    Self::LeaseCheckpoint => ::core::option::Option::Some("1.4.0"),
                    Self::TxnModeWriteWithSharedBuffer => ::core::option::Option::None,
                    Self::LegacyV1 => ::core::option::Option::None,
                }
            }
            #[doc = "默认是否开启：`Alpha` 为 `false`，`Beta` / `GA` 为 `true`，`Deprecated` 取声明。"]
            pub const fn enabled_by_default(self) -> bool {
                match self {
                    Self::CompactHashCheck => false,
                    Self::LeaseCheckpoint => true,
                    Self::TxnModeWriteWithSharedBuffer => true,
                    Self::LegacyV1 => false,
                }
            }
        }
    "#;

    #[test]
    fn expands_the_reference_enum_exactly() {
        assert_expands_to(SRC, EXPECTED);
    }

    #[test]
    fn inherent_impl_has_no_builder_and_uses_enabled_by_default() {
        let expanded = expansion(SRC);
        assert!(!expanded.contains("builder"), "{expanded}");
        assert!(!expanded.contains("FeatureGateBuilder"), "{expanded}");
        let tokens = flat(&expanded);
        assert!(!tokens.contains("fndefault("), "{tokens}");
        assert!(!tokens.contains("fnmask("), "{tokens}");
        assert!(
            tokens.contains("pubconstfnenabled_by_default(self)->bool"),
            "{tokens}"
        );
    }

    #[test]
    fn empty_enum_expands_to_empty_tables() {
        let src = "#[derive(Debug, Clone, Copy, FeatureSet)] enum Empty {}";
        let expected = r#"
            #[automatically_derived]
            impl ::feature_gates::__sealed::Sealed for Empty {}

            #[automatically_derived]
            impl ::feature_gates::FeatureSet for Empty {
                type Bits = u64;
                const META: &'static [::feature_gates::Meta] = &[];
                const ALL: &'static [Self] = &[];
                const DEFAULT_BITS: Self::Bits = 0u64;
                const LOCKED_MASK: Self::Bits = 0u64;
                const LOCKED_ON_BITS: Self::Bits = 0u64;
                #[inline]
                fn bit(self) -> ::feature_gates::Bit {
                    match self {}
                }
                #[inline]
                fn lookup(name: &str) -> ::core::option::Option<&'static ::feature_gates::Meta> {
                    Self::META.iter().find(|m| m.name == name)
                }
            }

            #[automatically_derived]
            impl Empty {
                #[doc(hidden)]
                const __NAME_INDEX: ::feature_gates::NameIndex<{ 8 }> =
                    ::feature_gates::build_name_index(Self::META);
                #[doc = "全部 Feature，声明顺序即位序号。"]
                pub const ALL: &'static [Self] = &[];
                #[doc = "`--feature-gates` 中使用的名字。"]
                pub const fn name(self) -> &'static str {
                    match self {}
                }
                #[doc = "生命周期阶段；阶段决定默认值与锁定。"]
                pub const fn stage(self) -> ::feature_gates::Stage {
                    match self {}
                }
                #[doc = "进入当前阶段的服务版本（`since = \"…\"`）；未声明为 `None`。"]
                pub const fn since(self) -> ::core::option::Option<&'static str> {
                    match self {}
                }
                #[doc = "默认是否开启：`Alpha` 为 `false`，`Beta` / `GA` 为 `true`，`Deprecated` 取声明。"]
                pub const fn enabled_by_default(self) -> bool {
                    match self {}
                }
            }
        "#;
        assert_expands_to(src, expected);
    }

    #[test]
    fn bits_width_follows_the_variant_count() {
        // 不超过 64 个是单个 u64；之后每 64 个一个字，N = ceil(n / 64)。
        for (count, bits) in [
            (0usize, "u64"),
            (1, "u64"),
            (64, "u64"),
            (65, "[u64;2]"),
            (128, "[u64;2]"),
            (129, "[u64;3]"),
            (256, "[u64;4]"),
        ] {
            let expanded = flat(&expansion(&alpha_enum(count)));
            let expected = format!("typeBits={bits};");
            assert!(
                expanded.contains(&expected),
                "{count} variants: no {expected}"
            );
            // 全部 Alpha：三组位全为零，字的个数与 Bits 一致。
            let zeros = match count {
                0..=64 => "0u64".to_owned(),
                n => format!("[{}]", vec!["0u64"; n.div_ceil(64)].join(",")),
            };
            for name in ["DEFAULT_BITS", "LOCKED_MASK", "LOCKED_ON_BITS"] {
                let expected = format!("const{name}:Self::Bits={zeros};");
                assert!(
                    expanded.contains(&expected),
                    "{count} variants: no {expected}"
                );
            }
        }
    }

    #[test]
    fn meta_rows_and_bit_arms_split_word_and_mask() {
        // 第 i 个 Feature 落在字 i / 64 的第 i % 64 位。
        for (count, last, word, shift) in [
            (1usize, "V0", 0usize, 0usize),
            (64, "V63", 0, 63),
            (65, "V64", 1, 0),
            (66, "V65", 1, 1),
            (129, "V128", 2, 0),
            (256, "V255", 3, 63),
        ] {
            let expanded = flat(&expansion(&alpha_enum(count)));
            let row = format!(
                "name:\"{last}\",word:{word},mask:1u64<<{shift},default:false,stage:::feature_gates::Stage::Alpha,lock_to_default:false}}"
            );
            assert!(
                expanded.contains(&row),
                "{count} variants: META row missing: {row}"
            );
            let arm =
                format!("Self::{last}=>::feature_gates::Bit{{word:{word},mask:1u64<<{shift}}}");
            assert!(
                expanded.contains(&arm),
                "{count} variants: bit() arm missing: {arm}"
            );
        }
    }

    #[test]
    fn bitsets_aggregate_bits_per_word() {
        let expanded = expansion(&wide_enum());
        let tokens = flat(&expanded);
        assert!(tokens.contains("typeBits=[u64;2];"), "{tokens}");
        // 默认开：V1、V64、V65。字 0 补齐到 64 位，字 1 只有 2 个 Feature。
        let word0 = format!("{:064b}", 1u64 << 1);
        let expected = format!("constDEFAULT_BITS:Self::Bits=[0b{word0}u64,0b11u64];");
        assert!(tokens.contains(&expected), "{tokens}");
        // 锁定：只有 V65（GA）；锁定且开：也只有 V65。
        assert!(
            tokens.contains("constLOCKED_MASK:Self::Bits=[0u64,0b10u64];"),
            "{tokens}"
        );
        assert!(
            tokens.contains("constLOCKED_ON_BITS:Self::Bits=[0u64,0b10u64];"),
            "{tokens}"
        );
        // 用 `--nocapture` 查看第 64、65 个 Feature 的展开片段。
        for (fragment, end) in [
            ("type Bits", "] ;"),
            ("const DEFAULT_BITS", ";"),
            ("const LOCKED_MASK", ";"),
            ("const LOCKED_ON_BITS", ";"),
            (":: feature_gates :: Meta { name : \"V64\"", "}"),
            (":: feature_gates :: Meta { name : \"V65\"", "}"),
            ("Self :: V64 => :: feature_gates :: Bit", "}"),
            ("Self :: V65 => :: feature_gates :: Bit", "}"),
        ] {
            println!("{}", excerpt(&expanded, fragment, end));
        }
    }
}
