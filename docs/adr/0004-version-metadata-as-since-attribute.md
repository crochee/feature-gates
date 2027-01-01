# 版本元数据用属性表达，只记 since

etcd / Kubernetes 的 gate 表给每段 (阶段, 默认值) 标了 Since / Until：运维据此知道某个写法从哪个
版本起报错，维护者据此排移除。本 crate 对应的是「Feature 进入当前阶段的服务版本」。

写法用属性而不是往阶段元组里再加元素：`#[since = "1.4.0"]`，和 rustc 的 `#[stable(since = "…")]`、
标准库的 `#[deprecated(since = "…")]` 一个路数——元数据挂在声明上，阶段元组只管行为。
往元组里加 `since = "…"` 还会让 `(Alpha, since = "…")` 与可选的 `$default:expr` 产生
`macro_rules!` 的 local ambiguity。

`macro_rules!` 看不进 `meta` 片段，无法从任意属性里挑出 `#[since]`，所以 Feature 上只接受
doc 注释与 `#[since]`，顺序固定。

只记 `since`，不记 `until`：当前构建里这一段的 Until 一定开着；写死的 Until 要么是历史（属于上一版
的文档），要么是猜测。阶段变化时下一版的 `since` 就是上一段的 Until。

## Consequences

- `Meta::since` / `Feature::SINCE` 为 `Option<&'static str>`，未声明为 `None`；`known_features()`
  自然带出。
- 不解析、不校验版本号格式：它是给人和文档工具看的，`1.4.0-beta` 这类写法也合法。
- Feature 上的其他属性不再被匹配；需要时再加一条显式的属性规则。

## 修订（ADR 0005 之后）

`since` 仍是属性，但作为 `#[stage(…)]` 的 key（`#[stage(Beta, since = "1.4.0")]`），由 derive 用 syn
解析——`macro_rules!` 看不进 `meta` 片段的限制不再存在，「只接受 doc 注释与 `#[since]`」的约束作废。
