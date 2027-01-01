# Feature / FeatureSet 密封，META 是每个 Feature 事实的唯一来源

每个 Feature 的事实（掩码、默认值、阶段、锁定）可以写在两处——`Feature` 的关联常量与 `META`
表格的一行——而没有任何东西检查两份副本一致：解析读 `META`，`is_enabled::<F>()` 读 trait
常量，一处修改就会让二者静默分叉。`FeatureSet` 若要求实现者手写四个可以从 `META` 推导出的
位掩码，一个 `LOCKED_ON_BITS = 0` 的手写实现能编译，并让按名查询与类型化查询给出不同答案。

我们决定：`Feature` / `FeatureSet` 密封（私有 supertrait），只有宏能实现；每个 Feature 的
常量全部按名从 `META` 派生（const fn，编译期求值）；`FeatureSet` 只要求 `META`，其余位掩码
与名字索引都是默认 body。不变量对全部实现成立，不需要任何一致性检查。

## Considered Options

- **保留公开可手写实现，加运行时/测试期一致性检查**：检查只能覆盖本 crate 的测试集，
  下游手写实现仍能绕过；且检查本身就是重复。放弃。
- **把 `META` 从接口上去掉，只留 `Feature` 常量**：按名查询、`known_features`、错误里的已知项
  列表都需要一张可迭代的表，没有它就得在运行时反射。放弃。

## Consequences

- 下游不能手写 `Feature` / `FeatureSet`；`feature_set!` 是唯一入口。
  需要非宏来源的 Feature（例如动态集合）不在此 crate 的范围内。
- 新增一种 Feature 事实只需改 `Meta` 与构造它的 `__meta`；宏自动派生。`Meta` 是
  `#[non_exhaustive]` 的，加字段不是破坏性变更。
- `Feature::NAME` / `STAGE` 保留（同样派生），不额外增加事实副本。

## 修订（ADR 0005 之后）

声明方式从 `feature_set!` 改为 `#[derive(FeatureSet)]` 到 enum 上：`Feature` trait 与每个 Feature 的
ZST 移除，密封与「META 是唯一事实来源」不变——derive 是唯一实现者，`META` 与 enum 上的
`name` / `stage` / `since` / `default` 由同一份变体声明生成。
