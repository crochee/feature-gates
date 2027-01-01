# Feature Gates

etcd / Kubernetes 风格 Feature Gate 库的领域语言。实现细节不在这里。

## Language

**Feature（特性）**:
一个可开关的行为：Feature set 所在 enum 的一个无字段变体，有名字、**默认值** 和 **阶段**。
_Avoid_: flag、option、toggle

**Feature set（特性集）**:
一个 `#[derive(FeatureSet)]` 的无字段 enum，一起声明、一起查询的一组 Feature（0–256 个）；
每个 set 对应一种 **Feature Gate**。
_Avoid_: group、category、registry

**Feature Gate（特性开关）**:
某一时刻一个 **Feature set** 中每个 **Feature** 的 **生效值** 快照；只读、可随意复制。
_Avoid_: config、state、settings

**阶段（Stage）**:
一个 **Feature** 在生命周期中所处的位置，写在 `#[stage(…)]`：Alpha（实验，默认关闭）、
Beta（预发布，默认开启）、GA（正式，恒为开启）、Deprecated（已废弃，开关仅为兼容保留，
默认值需声明）。阶段决定 **默认值** 与 **锁定**：GA / Deprecated 自动锁定，Alpha / Beta 不锁定。
_Avoid_: maturity、level

**默认值（Default）**:
没有任何 **输入串** 时一个 **Feature** 的取值；不声明时取 **阶段** 的默认（Alpha false、
Beta / GA true），**Deprecated** 必须声明。

**锁定（Locked）**:
一个 **Feature** 固定为其 **默认值**、拒绝任何覆盖的状态，由 **阶段** 决定、不可单独指定；
**GA** 之后移除开关前的最后一站。

**生效值（Effective value）**:
查询时读到的 **Feature** 取值；**锁定** 的 Feature 恒为 **默认值**。

**输入串（Raw input）**:
`Name1=true,Name2=false` 形式的文本；多个输入串可依次叠加，后者覆盖前者。

**未知 Feature（Unknown Feature）**:
**输入串** 中出现、但所属 **Feature set** 没有声明的名字。

**起始版本（Since）**:
一个 **Feature** 进入当前 **阶段** 的服务版本，`#[stage(…, since = "…")]` 声明、可省略。
纯元数据，不影响 **生效值**。

**掩码（Mask）**:
一组同属一个 **Feature set** 的 Feature，用于一次查询它们中任意或全部是否开启。
_Avoid_: bitmask、flags
