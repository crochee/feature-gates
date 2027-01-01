//! 把 `#[derive(FeatureSet)]` 的输入解析成 Feature 表：检查全部语法规则，错误带 span 报出。

use proc_macro2::{TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Data, DeriveInput, Error, Fields, Ident, Lit, LitStr, Meta, Result, Token, Variant,
};

/// 按名查表的索引只有 `u16` 个槽位、每个 Feature 占 4 个：一个 set 最多 256 个 Feature。
const MAX_FEATURES: usize = 256;

const ONLY_PLAIN_ENUM: &str = "FeatureSet only supports enums without generics";

/// 读不到阶段时的提示：整个属性缺失、`#[stage]`、`#[stage()]` 共用。
const MISSING_STAGE: &str = "missing #[stage(Alpha | Beta | GA | Deprecated)]";

/// `#[stage]` 的完整语法，跟在“此处应为 X”后面。
const SYNTAX: &str = "#[stage(stage, default = true | false, since = \"version\")]";

const DEFAULT_MUST_BE_BOOL: &str = "default must be `true` or `false`";

const SINCE_MUST_BE_STR: &str = "since must be a version string, e.g. \"1.4.0\"";

/// 一个变体代表的 Feature：其余事实都来自它的 `#[stage(...)]`。
pub(crate) struct Feature {
    /// 变体名，也是 `--feature-gates` 输入串里的名字。
    pub(crate) name: Ident,
    pub(crate) stage: Stage,
    /// 已按阶段解析过的默认值：省略时 `Alpha` 为 `false`、`Beta` / `GA` 为 `true`。
    pub(crate) default: bool,
    /// 进入当前阶段的服务版本；未声明为 `None`。
    pub(crate) since: Option<LitStr>,
}

/// Feature 的生命周期阶段，决定默认值与锁定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// 实验：默认关闭。
    Alpha,
    /// 预发布：默认开启。
    Beta,
    /// 正式：恒为开启且锁定，不能声明 `default`。
    GA,
    /// 已废弃：开关仅为兼容保留，锁定，必须声明 `default`。
    Deprecated,
}

impl Stage {
    /// 从 `#[stage(...)]` 的第一个 ident 读阶段；大小写必须完全一致。
    fn from_ident(ident: &Ident) -> Option<Self> {
        [
            ("Alpha", Self::Alpha),
            ("Beta", Self::Beta),
            ("GA", Self::GA),
            ("Deprecated", Self::Deprecated),
        ]
        .into_iter()
        .find(|(name, _)| ident == *name)
        .map(|(_, stage)| stage)
    }

    /// 不写 `default` 时的默认值；`Deprecated` 推不出（已 GA 为 true、已移除为 false），必须声明。
    fn implicit_default(self) -> Option<bool> {
        match self {
            Self::Alpha => Some(false),
            Self::Beta | Self::GA => Some(true),
            Self::Deprecated => None,
        }
    }

    /// `GA` / `Deprecated` 的开关不再使用，恒为锁定。
    pub(crate) fn is_locked(self) -> bool {
        matches!(self, Self::GA | Self::Deprecated)
    }

    /// 生成代码里引用的阶段路径。
    pub(crate) fn path(self) -> TokenStream {
        match self {
            Self::Alpha => quote! { ::feature_gates::Stage::Alpha },
            Self::Beta => quote! { ::feature_gates::Stage::Beta },
            Self::GA => quote! { ::feature_gates::Stage::GA },
            Self::Deprecated => quote! { ::feature_gates::Stage::Deprecated },
        }
    }
}

/// 解析 derive 的输入：逐个变体读 `#[stage(...)]`，返回按声明顺序排列的 Feature 表。
///
/// 不是无泛型的 enum 时只报这一条；其余错误跨变体合并，rustc 会一次全部显示。
pub(crate) fn analyze(input: &DeriveInput) -> Result<Vec<Feature>> {
    let variants = match &input.data {
        Data::Enum(data) => &data.variants,
        Data::Struct(_) | Data::Union(_) => {
            return Err(Error::new(input.ident.span(), ONLY_PLAIN_ENUM));
        }
    };
    // 没有参数时 `Generics` 打印不出任何 token，`new_spanned` 会退回到调用点，所以分开定位。
    let generics = &input.generics;
    if !generics.params.is_empty() {
        return Err(Error::new_spanned(generics, ONLY_PLAIN_ENUM));
    }
    if let Some(lt) = &generics.lt_token {
        return Err(Error::new(lt.span, ONLY_PLAIN_ENUM));
    }
    if let Some(where_clause) = &generics.where_clause {
        return Err(Error::new_spanned(where_clause, ONLY_PLAIN_ENUM));
    }

    let mut errors = None;
    for attr in input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("stage"))
    {
        combine(
            &mut errors,
            Error::new_spanned(attr, "#[stage] can only be applied to variants"),
        );
    }

    let mut features = Vec::with_capacity(variants.len());
    for (index, variant) in variants.iter().enumerate() {
        if index == MAX_FEATURES {
            combine(
                &mut errors,
                Error::new_spanned(variant, "at most 256 features are supported"),
            );
            break;
        }
        match variant_feature(variant) {
            Ok(feature) => features.push(feature),
            Err(err) => combine(&mut errors, err),
        }
    }
    errors.map_or(Ok(features), Err)
}

/// 读一个变体：必须无字段，恰好带一个合法的 `#[stage(...)]`。
///
/// 零字段的 `A()` / `A {}` 也算有字段：`Self::A` 在那里是构造函数而不是值。
fn variant_feature(variant: &Variant) -> Result<Feature> {
    if !matches!(variant.fields, Fields::Unit) {
        return Err(Error::new_spanned(
            variant,
            "feature variants must not have fields",
        ));
    }
    let mut stages = variant
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("stage"));
    let Some(stage) = stages.next() else {
        return Err(Error::new(variant.ident.span(), MISSING_STAGE));
    };
    if let Some(second) = stages.next() {
        return Err(Error::new_spanned(second, "duplicate #[stage]"));
    }
    let args = parse_stage_attr(stage)?;
    args.into_feature(variant.ident.clone(), stage)
}

/// 读 `#[stage(...)]` 的内容；括号缺失或为空都算没有声明阶段。
fn parse_stage_attr(attr: &Attribute) -> Result<StageArgs> {
    let Meta::List(list) = &attr.meta else {
        return Err(Error::new_spanned(attr, MISSING_STAGE));
    };
    list.parse_args_with(StageArgs::parse)
}

/// 把 `err` 并进 `into`：第一个直接放进去，之后的接在后面。
fn combine(into: &mut Option<Error>, err: Error) {
    match into {
        Some(first) => first.combine(err),
        None => *into = Some(err),
    }
}

/// “此处应为 X”的错误，span 落在当前 token 上（流末尾则是 `#[stage(...)]` 的右括号）。
fn expected(input: ParseStream<'_>, what: &str) -> Error {
    Error::new(input.span(), format!("expected `{what}` here: {SYNTAX}"))
}

/// 读 `= <字面量>`：缺 `=` 报“此处应为 `=`”，值不是字面量时按 `message` 报在值的首个 token 上。
fn literal(input: ParseStream<'_>, message: &str) -> Result<Lit> {
    input
        .parse::<Token![=]>()
        .map_err(|_| expected(input, "="))?;
    let span = input.span();
    input.parse().map_err(|_| Error::new(span, message))
}

/// `#[stage(...)]` 里写了什么：阶段与两个可选键；默认值还没按阶段解析。
struct StageArgs {
    stage: Stage,
    default: Option<bool>,
    since: Option<LitStr>,
}

impl Parse for StageArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let stage = input.step(|cursor| match cursor.token_tree() {
            Some((token, rest)) => {
                let stage = match &token {
                    TokenTree::Ident(ident) => Stage::from_ident(ident).map(|stage| (stage, rest)),
                    _ => None,
                };
                stage.ok_or_else(|| {
                    Error::new(
                        token.span(),
                        format!("unknown stage `{token}`: expected Alpha, Beta, GA or Deprecated"),
                    )
                })
            }
            None => Err(Error::new(input.span(), MISSING_STAGE)),
        })?;

        let mut args = Self {
            stage,
            default: None,
            since: None,
        };
        while !input.is_empty() {
            input
                .parse::<Token![,]>()
                .map_err(|_| expected(input, ","))?;
            if input.is_empty() {
                break;
            }
            let key: Ident = input
                .parse()
                .map_err(|_| Error::new(input.span(), "only `default` and `since` are allowed"))?;
            if key == "default" {
                if args.default.is_some() {
                    return Err(Error::new(key.span(), "duplicate `default`"));
                }
                if stage == Stage::GA {
                    return Err(Error::new(
                        key.span(),
                        "GA is always enabled and cannot declare `default`",
                    ));
                }
                let lit = literal(input, DEFAULT_MUST_BE_BOOL)?;
                let Lit::Bool(lit) = lit else {
                    return Err(Error::new(lit.span(), DEFAULT_MUST_BE_BOOL));
                };
                args.default = Some(lit.value());
            } else if key == "since" {
                if args.since.is_some() {
                    return Err(Error::new(key.span(), "duplicate `since`"));
                }
                let lit = literal(input, SINCE_MUST_BE_STR)?;
                let Lit::Str(lit) = lit else {
                    return Err(Error::new(lit.span(), SINCE_MUST_BE_STR));
                };
                args.since = Some(lit);
            } else {
                return Err(Error::new(
                    key.span(),
                    "only `default` and `since` are allowed",
                ));
            }
        }
        Ok(args)
    }
}

impl StageArgs {
    /// 按阶段解析默认值并组装 Feature；`Deprecated` 没写 `default` 时报在属性上。
    fn into_feature(self, name: Ident, attr: &Attribute) -> Result<Feature> {
        let default = match (self.default, self.stage.implicit_default()) {
            (Some(explicit), _) | (None, Some(explicit)) => explicit,
            (None, None) => {
                return Err(Error::new_spanned(
                    attr,
                    "`Deprecated` must declare `default` (`true` if it graduated to GA, `false` if it was removed)",
                ));
            }
        };
        Ok(Feature {
            name,
            stage: self.stage,
            default,
            since: self.since,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 解析 derive 输入并跑 `analyze`；源码里的 `#[derive(FeatureSet)]` 只是普通属性，syn 照常接受。
    fn analyze_str(src: &str) -> Result<Vec<Feature>> {
        let input = syn::parse_str::<DeriveInput>(src)?;
        analyze(&input)
    }

    /// 期望被拒绝，返回编译错误串：每条错误一个 `compile_error!`。
    /// `Error` 的 `Display` 只给第一条错误，所以这里走 `to_compile_error`。
    fn rejected(src: &str) -> String {
        match analyze_str(src) {
            Ok(features) => {
                let names: Vec<_> = features.iter().map(|f| f.name.to_string()).collect();
                panic!("should have been rejected: {src}\naccepted: {names:?}")
            }
            Err(err) => err.to_compile_error().to_string(),
        }
    }

    /// 恰好一条错误，文本逐字相符。
    fn assert_rejected(src: &str, message: &str) {
        let expected = Error::new(proc_macro2::Span::call_site(), message)
            .to_compile_error()
            .to_string();
        assert_eq!(rejected(src), expected, "src: {src}");
    }

    #[test]
    fn resolves_default_and_lock_from_stage() {
        let features = analyze_str(
            r#"
            #[derive(FeatureSet)]
            pub enum E {
                #[stage(Alpha)]
                A,
                #[stage(Alpha, default = true)]
                AOn,
                #[stage(Beta)]
                B,
                #[stage(Beta, default = false)]
                BOff,
                #[stage(GA)]
                G,
                #[stage(Deprecated, default = true)]
                Graduated,
                #[stage(Deprecated, default = false)]
                Removed,
                #[stage(Beta, default = false, since = "1.4.0")]
                Both,
                #[stage(Beta, since = "1.4.0", default = false)]
                BothReordered,
            }
            "#,
        )
        .unwrap();
        let rows: Vec<_> = features
            .iter()
            .map(|f| {
                (
                    f.name.to_string(),
                    f.stage,
                    f.default,
                    f.stage.is_locked(),
                    f.since.as_ref().map(LitStr::value),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("A".to_string(), Stage::Alpha, false, false, None),
                ("AOn".to_string(), Stage::Alpha, true, false, None),
                ("B".to_string(), Stage::Beta, true, false, None),
                ("BOff".to_string(), Stage::Beta, false, false, None),
                ("G".to_string(), Stage::GA, true, true, None),
                ("Graduated".to_string(), Stage::Deprecated, true, true, None),
                ("Removed".to_string(), Stage::Deprecated, false, true, None),
                (
                    "Both".to_string(),
                    Stage::Beta,
                    false,
                    false,
                    Some("1.4.0".to_string()),
                ),
                (
                    "BothReordered".to_string(),
                    Stage::Beta,
                    false,
                    false,
                    Some("1.4.0".to_string()),
                ),
            ]
        );
    }

    #[test]
    fn rule1_rejects_structs_and_unions() {
        assert_rejected(
            "#[derive(FeatureSet)] struct S { a: u8 }",
            "FeatureSet only supports enums without generics",
        );
        assert_rejected(
            "#[derive(FeatureSet)] union U { a: u8 }",
            "FeatureSet only supports enums without generics",
        );
    }

    #[test]
    fn rule1_rejects_generics_before_looking_at_variants() {
        // 变体本身还带字段：只报泛型这一条，证明规则 1 先于规则 2。
        assert_rejected(
            "#[derive(FeatureSet)] enum E<T> { #[stage(Alpha)] A(T) }",
            "FeatureSet only supports enums without generics",
        );
    }

    #[test]
    fn rule1_rejects_where_clauses() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E where u8: Copy { #[stage(Alpha)] A }",
            "FeatureSet only supports enums without generics",
        );
    }

    #[test]
    fn rule2_rejects_variants_with_fields() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha)] A(u8) }",
            "feature variants must not have fields",
        );
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha)] A { flag: bool } }",
            "feature variants must not have fields",
        );
        // 零字段的元组 / 结构变体也不行：`Self::A` 不是值。
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha)] A() }",
            "feature variants must not have fields",
        );
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha)] A {} }",
            "feature variants must not have fields",
        );
    }

    #[test]
    fn rule3_rejects_variants_without_stage() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { A }",
            "missing #[stage(Alpha | Beta | GA | Deprecated)]",
        );
        // 写错属性名等于没写。
        assert_rejected(
            r#"#[derive(FeatureSet)] enum E { #[since = "1.0"] A }"#,
            "missing #[stage(Alpha | Beta | GA | Deprecated)]",
        );
    }

    #[test]
    fn rule4_rejects_repeated_stage() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha)] #[stage(Beta)] A }",
            "duplicate #[stage]",
        );
    }

    #[test]
    fn rule5_rejects_stage_on_the_enum() {
        assert_rejected(
            "#[derive(FeatureSet)] #[stage(Alpha)] enum E { #[stage(Alpha)] A }",
            "#[stage] can only be applied to variants",
        );
    }

    #[test]
    fn rule6_rejects_unknown_stages() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Gamma)] A }",
            "unknown stage `Gamma`: expected Alpha, Beta, GA or Deprecated",
        );
        // 大小写必须一致。
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(ga)] A }",
            "unknown stage `ga`: expected Alpha, Beta, GA or Deprecated",
        );
    }

    #[test]
    fn rule7_rejects_default_on_ga() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(GA, default = true)] A }",
            "GA is always enabled and cannot declare `default`",
        );
    }

    #[test]
    fn rule8_rejects_deprecated_without_default() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Deprecated)] A }",
            "`Deprecated` must declare `default` (`true` if it graduated to GA, `false` if it was removed)",
        );
    }

    #[test]
    fn rule9_rejects_wrong_value_types() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha, default = 1)] A }",
            "default must be `true` or `false`",
        );
        assert_rejected(
            r#"#[derive(FeatureSet)] enum E { #[stage(Alpha, default = "true")] A }"#,
            "default must be `true` or `false`",
        );
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Beta, since = 1)] A }",
            r#"since must be a version string, e.g. "1.4.0""#,
        );
    }

    #[test]
    fn rule10_rejects_unknown_and_repeated_keys() {
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha, locked = true)] A }",
            "only `default` and `since` are allowed",
        );
        assert_rejected(
            r#"#[derive(FeatureSet)] enum E { #[stage(Alpha, since = "1.0", since = "2.0")] A }"#,
            "duplicate `since`",
        );
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha, default = false, default = true)] A }",
            "duplicate `default`",
        );
    }

    #[test]
    fn rule11_rejects_more_than_256_variants() {
        let variants = |count: usize| {
            (0..count)
                .map(|i| format!("#[stage(Alpha)] V{i}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        // 256 个正好用满名字索引。
        let full = format!("#[derive(FeatureSet)] enum E {{ {} }}", variants(256));
        assert_eq!(analyze_str(&full).unwrap().len(), 256);
        // 第 257 个被拒绝。
        let over = format!("#[derive(FeatureSet)] enum E {{ {} }}", variants(257));
        assert_rejected(&over, "at most 256 features are supported");
    }

    #[test]
    fn reports_every_variant_missing_stage() {
        // 规则 5 与变体上的错误也一起报。
        let err = rejected(
            "#[derive(FeatureSet)] #[stage(Alpha)] enum E { A, #[stage(Alpha)] B, C, #[stage(Deprecated)] D }",
        );
        assert_eq!(err.matches("compile_error").count(), 4, "{err}");
        assert_eq!(
            err.matches("missing #[stage(Alpha | Beta | GA | Deprecated)]")
                .count(),
            2
        );
    }

    #[test]
    fn rejects_malformed_stage_attributes() {
        const SYNTAX: &str = r#"#[stage(stage, default = true | false, since = "version")]"#;
        // 空 stage 与没有阶段一样处理。
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage()] A }",
            "missing #[stage(Alpha | Beta | GA | Deprecated)]",
        );
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage] A }",
            "missing #[stage(Alpha | Beta | GA | Deprecated)]",
        );
        // 第一个 token 不是 ident。
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(1)] A }",
            "unknown stage `1`: expected Alpha, Beta, GA or Deprecated",
        );
        assert_rejected(
            r#"#[derive(FeatureSet)] enum E { #[stage("Alpha")] A }"#,
            r#"unknown stage `"Alpha"`: expected Alpha, Beta, GA or Deprecated"#,
        );
        // 缺分隔符、缺 `=`。
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha default = true)] A }",
            &format!("expected `,` here: {SYNTAX}"),
        );
        assert_rejected(
            "#[derive(FeatureSet)] enum E { #[stage(Alpha, default true)] A }",
            &format!("expected `=` here: {SYNTAX}"),
        );
    }

    #[test]
    fn empty_enum_has_no_features() {
        assert!(
            analyze_str("#[derive(FeatureSet)] enum Empty {}")
                .unwrap()
                .is_empty()
        );
    }
}
