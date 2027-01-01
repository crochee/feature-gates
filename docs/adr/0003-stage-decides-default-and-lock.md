# 阶段决定默认值与锁定

etcd 对阶段的定义：Alpha「Disabled by default」、Beta「Enabled by default」、GA「The feature is always
enabled; you cannot disable it. The corresponding feature gate is no longer needed.」、Deprecated「The
feature gate is no longer in use. The feature has graduated to GA or been removed.」Kubernetes 对 Beta 的
措辞是「usually enabled by default」，其余相同。默认值与锁定都是阶段的推论，不是声明者的事实，
所以 `feature_set!` 只要求写阶段：

- `__resolve_default(stage, explicit)`：省略默认值时 `Alpha` → `false`、`Beta` / `GA` → `true`；
  显式写时 `Alpha` / `Beta` 可以偏离，`GA` 写 `false` 即 `E0080`，`Deprecated` 必须声明
  （已 GA 为 true、已移除为 false，推不出来）；
- `__stage_locked(stage)`：`GA` / `Deprecated` → `true`，`Alpha` / `Beta` → `false`。

协议在宏展开时就成立，不依赖声明者记得写，也不需要一条检查它的 const 断言。

## Considered Options

- **保留 `lock = true` 与显式默认值，只写进文档**：违反在运行时才以「特性被关掉」的形式暴露。放弃。
- **保留参数，用 const 断言强制 `GA` / `Deprecated` 必须写 `lock = true`**：正确，但让声明者重复阶段
  已经表达的事实，忘了写换来一条编译错误。放弃。
- **`Alpha` / `Beta` 必须写默认值**：默认值就是阶段定义的一部分，让声明者重复它只会多写、多想；
  偏离时再显式写。放弃。
- **`GA` 默认值留给声明者（`(GA, false)` 表示代码已定稿、固定关闭）**：与「恒为开启」矛盾；「开关不再
  使用、固定关闭」正是 `Deprecated` 的含义。放弃。
- **`Deprecated` 默认值也省略**：已 GA（true）与已移除（false）两种都常见——Kubernetes 的
  Graduated/Deprecated 表里都有——没有可推出的值。放弃。
- **保留 `lock` 供 `Alpha` / `Beta` 使用（GA 之前就禁止切换）**：本 crate 没有这个场景；需要时
  `Deprecated` 已覆盖。少一个参数就少一类矛盾。放弃。
- **加 `Removed` 阶段，名字保留为 no-op**：etcd / Kubernetes 移除 gate 后该名字直接成为未知 gate。
  保留为 no-op 是对协议的扩展，不是对齐；过渡期用 `Deprecated` 覆盖。`Stage` 已 `#[non_exhaustive]`，
  需要时再加。

## Consequences

- `lock = …` 从语法中移除，`(GA, false)` 成为编译错误：已写它们的声明编译失败，0.x 内允许的破坏性变更。
- 锁定的 Feature 仍接受等于默认值的写法（`Name=false` 对默认关闭的 Feature 是 no-op），只有改成
  非默认值才报 `Error::LockedFeature`；旧配置里残留的条目因此不必立刻清理。
- 测试夹具里「锁定为 false」的 Feature 从 `(GA, false)` 改为 `(Deprecated, false)`；基准与零分配夹具里
  合成的 `GA` / `Deprecated` 改成 `Alpha`——它们会被自动锁定，而夹具的输入串要改写这些位。
  只改阶段标签，位布局不变，基线不受影响。

## 修订（ADR 0005 之后）

规则不变，校验从 `__resolve_default` / `__stage_locked` 的 const panic 改为 `#[derive(FeatureSet)]`
里带 span 的诊断；写法从 `(Stage, default)` 改为 `#[stage(Stage, default = …)]`。
