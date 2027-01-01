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
//! `default`（已 GA 的为 `true`，已移除的为 `false`）。变体最多 64 个，声明顺序即 bitset 中的位序号。
//!
//! 生成三个 `impl`：`::feature_gates::__sealed::Sealed`、`::feature_gates::FeatureSet`，以及固有方法
//! `builder` / `ALL` / `name` / `stage` / `since` / `default`。`Debug`、`Clone`、`Copy` 等请自行 derive。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use proc_macro::TokenStream;
use proc_macro2::{Literal, TokenStream as TokenStream2};
use quote::quote;
use syn::ext::IdentExt;
use syn::{DeriveInput, parse_macro_input};

mod analyze;

use analyze::Feature;

/// 生成 `Sealed` / `FeatureSet` 实现与固有方法；`features` 必须与 `input` 的变体一一对应。
fn expand(input: &DeriveInput, features: &[Feature]) -> TokenStream2 {
    let enum_name = &input.ident;
    let meta = features
        .iter()
        .enumerate()
        .map(|(index, feature)| {
            let name = feature.name.unraw().to_string();
            let shift = Literal::usize_unsuffixed(index);
            let default = feature.default;
            let stage = feature.stage.path();
            let lock_to_default = feature.stage.is_locked();
            quote! {
                ::feature_gates::Meta { name: #name, mask: 1u64 << #shift, default: #default, stage: #stage, lock_to_default: #lock_to_default },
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
    let masks = features
        .iter()
        .enumerate()
        .map(|(index, feature)| {
            let variant = &feature.name;
            let shift = Literal::usize_unsuffixed(index);
            quote! { Self::#variant => 1u64 << #shift, }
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

    quote! {
        #[automatically_derived]
        impl ::feature_gates::__sealed::Sealed for #enum_name {}

        #[automatically_derived]
        impl ::feature_gates::FeatureSet for #enum_name {
            const META: &'static [::feature_gates::Meta] = &[#meta];
            const ALL: &'static [Self] = &[#all];
            #[inline]
            fn mask(self) -> u64 {
                match self {
                    #masks
                }
            }
        }

        #[automatically_derived]
        impl #enum_name {
            #[doc = "从默认值出发的 builder：叠加若干次 `try_parse` 后 `build`。"]
            #[must_use]
            pub fn builder() -> ::feature_gates::FeatureGateBuilder<Self> {
                ::feature_gates::FeatureGateBuilder::<Self>::new()
            }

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
            #[doc = "默认值：`Alpha` 为 `false`，`Beta` / `GA` 为 `true`，`Deprecated` 取声明。"]
            pub const fn default(self) -> bool {
                match self {
                    #defaults
                }
            }
        }
    }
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

    /// 断言展开与 `expected` 逐 token 相同。`TokenStream` 的 `Display` 空格取决于 token 间距
    /// （同一个 `&'static` 两边可能印得不同），不是契约的一部分，所以去掉全部空白再比。
    fn assert_expands_to(src: &str, expected: &str) {
        let actual = expansion(src);
        let flat = |tokens: &str| tokens.split_whitespace().collect::<String>();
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
    const EXPECTED: &str = r#"
        #[automatically_derived]
        impl ::feature_gates::__sealed::Sealed for AppFeatures {}

        #[automatically_derived]
        impl ::feature_gates::FeatureSet for AppFeatures {
            const META: &'static [::feature_gates::Meta] = &[
                ::feature_gates::Meta { name: "CompactHashCheck", mask: 1u64 << 0, default: false, stage: ::feature_gates::Stage::Alpha, lock_to_default: false },
                ::feature_gates::Meta { name: "LeaseCheckpoint", mask: 1u64 << 1, default: true, stage: ::feature_gates::Stage::Beta, lock_to_default: false },
                ::feature_gates::Meta { name: "TxnModeWriteWithSharedBuffer", mask: 1u64 << 2, default: true, stage: ::feature_gates::Stage::GA, lock_to_default: true },
                ::feature_gates::Meta { name: "LegacyV1", mask: 1u64 << 3, default: false, stage: ::feature_gates::Stage::Deprecated, lock_to_default: true },
            ];
            const ALL: &'static [Self] = &[Self::CompactHashCheck, Self::LeaseCheckpoint, Self::TxnModeWriteWithSharedBuffer, Self::LegacyV1,];
            #[inline]
            fn mask(self) -> u64 {
                match self {
                    Self::CompactHashCheck => 1u64 << 0,
                    Self::LeaseCheckpoint => 1u64 << 1,
                    Self::TxnModeWriteWithSharedBuffer => 1u64 << 2,
                    Self::LegacyV1 => 1u64 << 3,
                }
            }
        }

        #[automatically_derived]
        impl AppFeatures {
            #[doc = "从默认值出发的 builder：叠加若干次 `try_parse` 后 `build`。"]
            #[must_use]
            pub fn builder() -> ::feature_gates::FeatureGateBuilder<Self> {
                ::feature_gates::FeatureGateBuilder::<Self>::new()
            }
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
            #[doc = "默认值：`Alpha` 为 `false`，`Beta` / `GA` 为 `true`，`Deprecated` 取声明。"]
            pub const fn default(self) -> bool {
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
    fn empty_enum_expands_to_empty_tables() {
        let src = "#[derive(Debug, Clone, Copy, FeatureSet)] enum Empty {}";
        let expected = r#"
            #[automatically_derived]
            impl ::feature_gates::__sealed::Sealed for Empty {}

            #[automatically_derived]
            impl ::feature_gates::FeatureSet for Empty {
                const META: &'static [::feature_gates::Meta] = &[];
                const ALL: &'static [Self] = &[];
                #[inline]
                fn mask(self) -> u64 {
                    match self {}
                }
            }

            #[automatically_derived]
            impl Empty {
                #[doc = "从默认值出发的 builder：叠加若干次 `try_parse` 后 `build`。"]
                #[must_use]
                pub fn builder() -> ::feature_gates::FeatureGateBuilder<Self> {
                    ::feature_gates::FeatureGateBuilder::<Self>::new()
                }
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
                #[doc = "默认值：`Alpha` 为 `false`，`Beta` / `GA` 为 `true`，`Deprecated` 取声明。"]
                pub const fn default(self) -> bool {
                    match self {}
                }
            }
        "#;
        assert_expands_to(src, expected);
    }

    #[test]
    fn last_bit_fits_the_bitset() {
        let variants = (0..64)
            .map(|i| format!("#[stage(Alpha)] V{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let expanded = expansion(&format!("#[derive(FeatureSet)] enum E {{ {variants} }}"));
        assert_eq!(expanded.matches("lock_to_default").count(), 64);
        assert!(expanded.contains("1u64 << 63"), "{expanded}");
    }
}
