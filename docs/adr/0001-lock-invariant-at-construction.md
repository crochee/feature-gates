# 锁定项的不变量在构造时保证，查询只做位测试

Feature Gate 的查询在业务热路径上，不能为「锁定的 Feature 恒为默认值」这条规则付任何
单次查询成本。如果在各查询路径里分别归一化，`bits` / `any_enabled` / `all_enabled` 要么同样
付这笔成本，要么与 `is_enabled` / `is_enabled_named` / `known_features` 给出不同答案
（`gate.any_enabled(C::MASK)` 可能与 `gate.c()` 矛盾）。

我们让**存储位本身**满足不变量：每个锁定位都等于它的默认值。只有两个构造点：
`try_parse` 拒绝覆盖锁定项；`from_bits` 把锁定位归一化（`META` 之外的位原样保留，便于往返）。
于是所有查询都是对存储位的纯位测试，彼此必然一致，不需要任何归一化运算。

## Considered Options

- **每次查询归一化 effective bits**：一个私有 `effective_bits()` 供全部查询使用。正确，但每次
  查询多两次运算，热路径上有可测的代价；且 `bits()` 需要另设 `raw_bits()` 来区分两种语义。放弃。
- **只在部分查询里归一化，靠文档约束掩码**：`from_bits` 的文档无法兑现，`any_enabled` /
  `all_enabled` 是陷阱。放弃。

## Consequences

- `from_bits(x)` 不保证 `bits() == x`：锁定位会被改写。这是有意的——需要原始位的调用方
  不应通过 `FeatureGate` 传递它们。
- `LOCKED_MASK` / `LOCKED_ON_BITS` 只有 `from_bits` 读取，不是接口的一部分（默认 body 派生）。
- 不变量由 `every_query_path_agrees` 与 `from_bits_normalizes_locked_bits` 钉住。
