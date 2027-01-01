# 用 derive 到 enum 取代 feature_set! 宏

状态：accepted（crochee，2027-01-01）。取代 `feature_set!` 声明方式；ADR 0002–0004 的规则不变，
改由 derive 校验。

## 背景

`feature_set!` 是一个 DSL：`paste!` 拼 snake_case 访问器与索引枚举、按名 const 查表派生每个 ZST 的
常量、const 断言拦违规、扩展 trait 提供访问器。代价：

- `paste` 已停止维护（RUSTSEC-2024-0436），是唯一的依赖也是唯一的审计例外；
- rust-analyzer 看不懂 `paste!` 的 `[<>]` 语法，对 `feature_set!` 报假错误；
- 违规以 `E0080` const panic 报出，没有 span 指向出错的声明；
- 每个 Feature 的 ZST、`Feature` / `FeatureOf` / `<Set>Ext`、`RESERVED` 清单和 12 条 compile_fail doctest
  都只为访问器与类型化查询存在。

约束（数字与来源）：查询热路径仍是一次位测试，预算 `is_enabled` 0.48 ns（AGENTS.md 性能基线，
criterion 0.8，rustc 1.101）；解析成功路径零堆分配（`tests/zero_alloc.rs`）；运行时零依赖不变，
编译期依赖允许 syn / quote / proc-macro2（MSRV ≤ 1.61，MIT OR Apache-2.0）；Feature 数 0–64。

## 候选

- **A. `#[derive(FeatureSet)]` 到无字段 enum 上（采用）**。赢在：真实类型、真实属性、IDE 可见、
  带 span 的诊断、去掉 `paste`；输在：编译期多三个 crate、发布要先发 derive。
- **B. 保留 `feature_set!`，只去掉 `paste` 与访问器**。赢在零依赖、改动小；输在仍是 DSL、IDE 依旧盲。
- **C. 现状**。输在上述全部代价。

## 决策

```rust
#[derive(Debug, Clone, Copy, FeatureSet)]
pub enum AppFeatures {
    #[stage(Alpha)]
    CompactHashCheck,
    #[stage(Beta, since = "1.4.0")]
    LeaseCheckpoint,
    #[stage(GA)]
    TxnModeWriteWithSharedBuffer,
    #[stage(Deprecated, default = false)]
    LegacyV1,
}
```

- derive 只实现密封的 `FeatureSet`（`META` / `ALL` / `mask`），并生成 enum 上的 `ALL` / `name` /
  `stage` / `since` / `default` / `builder()`；不生成 `Copy` / `Clone` / `Debug`（与用户自己的 derive 冲突）。
- 阶段规则（ADR 0003）与版本元数据（ADR 0004）不变，改为在 derive 里校验并以 span 报错。
- 查询用 `gate.is_enabled(Set::X)`；`known_features()` 产出 `(S, bool)`；`Meta` 降为隐藏的内部行，
  `FeatureInfo` / `Feature` / `FeatureOf` / `<Set>Ext` / 访问器全部移除。
- 不再有 const fn 的 `is_enabled`：它要在泛型上下文里调 `S::mask`，stable 上 const fn 不能调 trait 方法。
  const 上下文仍可用 `DEFAULT` / `from_bits` / `bits` 与 `Mask` 运算。
- 仓库改为 `crates/` 布局的虚拟 workspace：`crates/feature-gates`（库）与 `crates/feature-gates-derive`。

## 后果

- 更难：发布顺序（先 `feature-gates-derive`，版本号同步）；CI 全部加 `--workspace`；`cargo package` 两个包。
- 禁止：带字段的变体、泛型 enum、超过 64 个变体、`GA` 声明 `default`、`Deprecated` 不声明 `default`。
- 热路径风险：`is_enabled` 的掩码来自 `const fn mask(self)` 的 `match`，常量参数依赖内联后折叠——
  以 0.48 ns 为预算重跑 `cargo bench -p feature-gates --bench gate`。
- 复审触发：`is_enabled` 相对基线回退 >10%，或 syn 升级带来 MSRV 超过当前 rust-version。
