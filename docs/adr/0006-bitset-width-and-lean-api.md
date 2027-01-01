# 位集宽度随变体数伸缩，公共面收敛到 FeatureGate + Mask + derive 方法

状态：accepted（crochee，2027-01-01）。补充 ADR 0005；取代其中「Feature 数 0–64」的约束与
`FeatureGateBuilder`。

## 背景

ADR 0005 把声明搬到了 enum 上，derive 看得见变体数，于是 `FeatureGate<S>` 不必再写死 `u64`。
同时 0.1.0 的公开面有 25 项，其中 `FeatureGateBuilder`、`bits` / `from_bits`、`Mask::ALL` /
`Mask::bits` 要么重复、要么泄漏内部表示；用户只该看到「声明、解析、查询」。

约束（数字与来源）：`is_enabled` 常量变体 0.48 ns、`try_parse` 64 对 1.17 µs（AGENTS.md 性能基线，
criterion 0.8，rustc 1.101）；解析成功路径零堆分配；运行时零依赖。

## 候选

- **A. `FeatureSet::Bits` 关联类型，derive 按变体数选 `u64` / `[u64; N]`（采用）**。赢在：库对
  位集泛型、`u64` 情形单态化后字下标恒为 0 折叠掉、上限只受名字索引限制；输在：查询经过 trait
  方法，stable 上 const fn 不能再调，`from_bits` 也不再 const。
- **B. 保留 `u64`，超过 64 个 Feature 报错**。赢在零改动；输在 k8s 已有 ~150 个 gate，64 不够。
- **C. 为宽 set 另开 `WideFeatureGate<S>`**。赢在窄路径一字不改；输在两套类型、两套 API。

## 决策

- `FeatureSet::Bits: Bits`：≤ 64 个变体为 `u64`，否则 `[u64; N]`（`N = ceil(n / 64)`）。derive
  生成 `META` 行（`word` / `mask`）、`DEFAULT_BITS` / `LOCKED_MASK` / `LOCKED_ON_BITS` 字面量与
  `fn bit(self) -> Bit`；库对 `Bits` 泛型（`get` / `set` / `clear` / `overlay` / `or` / `intersects` /
  `contains` / `from_bit`）。
- 名字索引槽宽 `u8` → `u16`、槽数 256 → 1024，上限 64 → 256；超过即 derive 报错。
- 解析入口：`impl FromStr for FeatureGate<S>`（`DEFAULT` 加一层）与 `with_overrides(self, raw)`
  （按值叠加，失败时原 gate 不变）。`FeatureGateBuilder` 与 derive 生成的 `builder()` 移除。
- 隐藏 `bits` / `from_bits` / `Mask::bits`，移除 `Mask::ALL`（需要第五个 derive 常量才能 const，
  不值得）；`default()` 改名 `enabled_by_default()`，避免与 `Default::default` 混淆。

## 后果

- 公开面 25 → 18 项；clap 集成不再需要 `value_parser = …`。
- `const` 上下文只剩 `FeatureGate::DEFAULT`；`any_enabled` / `all_enabled` / `is_enabled` 不再 const。
- 更难：derive 与库的契约多了 `Bits` / `Bit` 与三个位集常量；改任何一个都要同时改两边。
- 复审触发：`is_enabled` 常量变体相对 0.48 ns 回退 >10%，或 `try_parse` 64 对相对 1.17 µs 回退 >10%。

## 实施记录（2027-01-01）

- `NameIndex` 槽数改为关联常量 `N`，由 derive 按 `index_slot_count(n)` 选定（8–1024）。固定 1024 槽时
  64 个 Feature 的按名查询 5.36 ns（旧基线 4.8）；自适应后 4.82 ns。生成的指令逐条相同，差别只在表
  的大小（2 KB vs 512 B）。
- `Meta.word: u8`：`usize` 让行从 32 字节涨到 40，64 对解析 1.29 µs；`u8` 回到 1.24 µs。
- `lookup` 从 trait 默认方法改为 derive 生成的 trait 方法，索引是 enum 上的隐藏 inherent 常量
  `__NAME_INDEX`：关联常量的类型不能依赖 `Self`。
- 最终基线（AGENTS.md）：`is_enabled` 常量 0.48 ns、运行时 0.86 ns、`any_enabled` 0.73 ns，与旧 API
  相同；`try_parse` 64 对 1.24 µs（+6%，启动时一次）；按名查询 4.8 ns（持平）。

## 性能剖析（2027-01-01，提交 d0d7b05ec9 之后）

反汇编 `with_overrides<Big>`（526 条指令）与微基准：

- **名字哈希**：`hash_name` 是 const fn，内部用 `while j < 8 { k |= byte << 8j }` 拼 8 字节字，
  LLVM 不把它变成 64 位加载——编译出 5 次 `movzbl` + `shl` + `or`，112 条指令、不能内联。
  运行时改用 `hash_name_rt`（`as_chunks::<8>()` + `from_le_bytes`），编译成 `xorq 8(%rdi), %rax`
  式的真加载。const 版本保留给索引构建，两者逐位相同（`hash_runtime_matches_const`）。
  效果：64 对解析 1.24 → 1.12 µs（原基线 1.17），按名查询 4.8 → 3.9 ns。
- **`trim`**：已有 `is_ascii` 快路径走 `trim_ascii`（SWAR，内联）；`trim_matches` 符号只是非 ASCII
  回退，热路径不执行。无需改动。
- **`split(',')` / `split_once('=')`**：走 `memchr` 的 CPU 特性分派（GOT 间接调用）。短名字比内联
  `position()` 慢约 0.2 ns，长名字反而快；不值得改。
- **`is_enabled(&self, S)` vs `(self, S)`**：生成完全相同的代码（`cmpb` + `setne`），`&self` 无开销。
  运行时变体 0.88 ns 对常量 0.48 ns 的差距就是那一条 `cmpb` 加一次变体选择，是变体在运行时才知道
  的固有成本；常量变体被折叠成 `setne`。
