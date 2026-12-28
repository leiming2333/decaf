# Step 1：Java → Rust 翻译映射说明

> 输入：`java-in/AccountLedger.java`（135 行，JDK 25 编译运行）
> 参考基准（golden，Rust 版必须逐字节对齐）：
>
> ```text
> seq1=1
> seq2=2
> seq3=3
> balanceA=12.01
> balanceB=7.50
> balanceZ=<none>
> time=2025-01-01 00:00:00
> total=3
> err1=accountId must not be empty
> err2=amount must be positive: -0.01
> err3=epochMillis must not be negative
> ```

本文档只做 Step 1 的映射决策与风险交底，不含任何 Rust 代码实现。

---

## 0. 源码逐行语义梳理（决策依据）

在给结论之前，先固化 Java 侧的精确行为，后面所有映射判断都以此为准。

| 行号 | 代码 | 精确行为 |
|---|---|---|
| 27–42 | `Entry{accountId, amount, epochMillis}` + `toString()` | 字段全 `final`；`toString` 用 `setScale(2, HALF_UP).toPlainString()`。**本程序从未打印 `Entry.toString()`**，它是死代码，但揭示了作者的金额展示口径，实现时保留同口径 `Display`。 |
| 40 | `amount.setScale(2, HALF_UP).toPlainString()` | `toPlainString()` 是不带科学计数法的定点文本 → 对应 Rust `Display`/`to_string()`（不用 `Debug`，`Debug` 会输出 `Decimal("...")`）。 |
| 44 | `Map<String, List<Entry>> byAccount = new ConcurrentHashMap<>()` | 外层并发、内层 `ArrayList` 非线程安全，靠 59 行的 `synchronized` 兜住写路径。 |
| 45 | `ZoneId displayZone` | 构造期注入、不可变，`final`。 |
| 46 | `long sequence = 0L` | 类级单调计数器，**在所有账户间共享**，不是每个账户各自的序号。 |
| 48–53 | 构造器 null 校验 | `displayZone == null` → `IAE("displayZone must not be null")`。 |
| 59 | `synchronized long record(...)` | 锁的是 **`this`**，整对象互斥；`sequence` 自增、`computeIfAbsent`、`List.add` 全在同一临界区。 |
| 60 | `accountId == null \|\| accountId.isEmpty()` | null 与空串**共用一条消息**：`accountId must not be empty`。 **`isEmpty()` 不做 trim**，`" "` 是合法 id。 |
| 63–65 | `amount == null` | `amount must not be null`（golden 未覆盖该分支，但 API 必须保留）。 |
| 66–68 | `amount.signum() <= 0` | **`signum()` 作用于原始标度**，没有先 `setScale(2)`。于是 `0.001` 被判为**正数而放行**，随后在 73 行被舍入成 `0.00`。消息里 `amount.toPlainString()` 也是**原始值**，不是舍入后的值。 |
| 69–71 | `epochMillis < 0` | 该校验位于**最后**，所以 err 优先级为 accountId → amount-null → amount-正 → epochMillis。 |
| 72 | `long seq = ++sequence` | 先自增后取值 → 首个返回值是 `1`（golden `seq1=1`）。 |
| 73 | `new Entry(accountId, amount.setScale(2, HALF_UP), epochMillis)` | **入账时就已量化到分**。`10.005 → 10.01`，`2.004 → 2.00`，`7.5 → 7.50`。 |
| 74 | `computeIfAbsent(...).add(entry)` | 键不存在即建桶。 |
| 79–89 | `balanceOf` | **无 null 校验**：`balanceOf(null)` 会走 `ConcurrentHashMap.get(null)` 抛 `NullPointerException`（不是 IAE）。无条目与账户不存在**不区分**，都返回 `Optional.empty()` → 打印 `<none>`。求和基准 `BigDecimal.ZERO`，中途值为 `10.01 + 2.00 = 12.01`，末尾再 `setScale(2, HALF_UP)` 是**空操作**。 |
| 92–95 | `formatTime` | `Instant.ofEpochMilli(ms).atZone(displayZone).format("yyyy-MM-dd HH:mm:ss")`，模式里的 `yyyy` 是 **calendar year**（`u` = proleptic year），两者对 CE 年份等价。 |
| 98–104 | `totalEntries(): int` | `int` 累加，每桶 `list.size()`。真实溢出发生在约 21.47 亿条。 |
| 108 | `ZoneId.of("Asia/Shanghai")` | **字符串本身**就是 `toString()` 的值——这是 `displayZone must not be null` 之外唯一可能泄漏时区文本的地方，实现时必须保留原字符串。 |
| 109–111 | 三次 `record` | `10.005 @ 1735660800000`、`2.004 @ 1735664400000`、`7.5 @ 0`。**`epochMillis = 0` 合法**（只拒负数），golden 的 `seq3` / `balanceB` 依赖此行为。 |
| 113–115 | `balanceOf(...).map(toPlainString).orElse("<none>")` | 三个分支：`12.01` / `7.50` / `<none>`。注意 `7.5` 必须打印成 `7.50`——两位小数由 `setScale(2)` 保证，**不能用 `f64` + `printf("%.2f")` 蒙对，也不能打印成 `7.5`**。 |

已用独立计算核验：`1735660800000 ms = UTC 2024-12-31 16:00:00 = Asia/Shanghai 2025-01-01 00:00:00` ✅ 与 `time=` 一致；`10.005→10.01`、`2.004→2.00`、`10.01+2.00=12.01` ✅ 与 `balanceA=12.01` 一致；`7.5→7.50` ✅ 与 `balanceB=7.50` 一致。

---

## 1. 类型映射表

**全局前置决策（本文档的总纲）：金额一律用「分为单位的定点整数 `i64`」，不引入 `rust_decimal`。** 理由见 1.1，其余每行都建立在该结论上。

| # | Java 类型 / 构造 | Rust 对应物（最终选型） | 选择理由 | 被否掉的替代方案及原因 |
|---|---|---|---|---|
| 1 | `BigDecimal`（金额） | `Cent(i64)` 新类型，1 分 = `1i64`；`Entry.amount: Cent` | 见 1.1 完整论证：本程序只有 2 位小数的加/比/量化，定点整数可做到**逐字节可预测**，零依赖、零 panic、无上下文歧义 | `rust_decimal`：多一个依赖且舍入实现需额外校验（1.2） |
| 2 | `Optional<BigDecimal>`（`balanceOf` 返回值） | `Option<Cent>` | Java 的三态语义（不存在 / 存在但空 / 存在有值）在 `Option` 下**天然重合**：前两者都必须是 `<none>`，与 golden `balanceZ=<none>` 一致 | `Result<Option<_>, _>`：无错误来源，纯噪音；`Cent` + `0` 哨兵值：会把「不存在」错报成 `0.0` |
| 3 | `Map<String, List<Entry>>` + `ConcurrentHashMap` | `HashMap<Box<str>, Vec<Entry>>`（**裸 `std::collections::HashMap`，不用并发容器**） | 见 1.3：`&mut self` + `Mutex` 已给出互斥，并发容器在这里是纯冗余；`Box<str>` 比 `String` 省 8 字节容量字段，与 `Vec<String>` 入参重复持有相比仍是必要的 | `DashMap`：`&self` 写路径会与 `Mutex<sequence>` 的「同一临界区」语义冲突；`BTreeMap`：额外付出 `O(log n)` 且无确定性输出需求（见下）；`IndexMap`：无理由 |
| 4 | `synchronized` 实例方法 | `Mutex<LedgerInner>`，锁包住 `sequence + by_account`（**一把锁、粗粒度**） | 见 1.4：Java 锁的就是 `this` 整对象，粗粒度才是忠实映射；`record` 需要「`sequence` 自增 + 追加」原子，拆两把锁只会制造新的交错 | `RwLock`：**读写比不满足**——`record`（写）与 `balanceOf` / `totalEntries`（读）在这种账本里同频，且 `record` 是主路径，`RwLock` 的额外记账成本换不来收益；`parking_lot::Mutex`：可作为后续微优化，当前默认 `std` |
| 5 | `long sequence` | `u64`，字段初始 `0`，每次 `self.sequence += 1` 后**取值返回** | Java 里 `sequence` 永不为负，`u64` 精确表达「非负计数」；`++sequence` 的先增后取在 `u64` 下同样成立 | `i64`：保留了一个永不出现的负数区间；`AtomicU64`：锁已经在临界区内，多一层原子读写无收益且破坏「同一临界区」叙事 |
| 6 | `record(...)` 返回 `long`（序号） | `fn record(...) -> Result<u64, LedgerError>` | 错误处理纪律要求「禁用 panic 语义」，`long` 的返回值本身不带错误通道，必须换成 `Result` | 直接返回 `u64` + 内部 panic：违反全局约束 3（严禁随意 `unwrap()` / 用异常替代 `Result`） |
| 7 | `long epochMillis` | `i64`（**入参**与 `Entry` 字段都是 `i64`） | 毫秒时间戳必须与 Java `long` 同宽同号；`i64` 毫秒可覆盖约 ±2.92 亿年，远超业务需要。保持 `i64` 还让「负数校验」有明确的类型内定义 | `u64`：会把 `-5` 变成「取值错误」，`err3` 就无法按 Java 的 IAE 语义产出；`i32`：直接丢失毫秒宽度 |
| 8 | `long epochMillis` → 时刻 | `chrono::DateTime<Utc>::from_timestamp_millis(ms) -> Option<DateTime<Utc>>` | 返回 `Option`，把「超出可表示范围」变成错误分支（`LedgerError::TimestampOutOfRange`），而不是 panic | `Local.timestamp_millis_opt(ms)`：多绕一步且引入本地时区分支（非确定性） |
| 9 | `int totalEntries()` | `usize`（内部），对外建议 `u32` 或 `usize`——**本文档结论：`usize`** | 见 1.5：Java 的 `int` 在这函数里是**缺陷而非规格**，golden 只验证 `total=3`。用 `usize` 既不可能在 64 位平台错，也不需要 `checked_add` 的样板 | 照抄 `i32`：等于把 21.47 亿条即回绕的缺陷一起搬过来；`i64`：可以，但与「长度/容量」的惯用类型不一致 |
| 10 | `String accountId`（字段/键） | `Box<str>`（键与 `Entry` 字段） | 创建后不再增长的标识符，`Box<str>` 省 8 字节；同时避免 `String` 在 key 与 `entry.account_id` 里的双份容量字段 | `Arc<str>`：需要在多处共享才值得，这里不需要克隆共享（`Entry` 自持有一份）；`&'a str`：`self` 借出后无法再 `&mut` 写入，见 1.6 |
| 11 | `String accountId`（入参） | `&str`（`record(&mut self, account_id: &str, ...)`） | **结论：用 `&str`，不用 `Option<&str>`**，见 1.6 | `Option<&str>`：会改变错误优先级与消息分支，破坏 golden 语义 |
| 12 | `String.isEmpty()` / `null` | `account_id.is_empty()`（`&str` 上天生非 null） | 见 1.6：null 与空串共用 `accountId must not be empty`，合并为**一个分支**正好复现 Java 的消息 | `Option<&str>` 分两支：会多出一个 golden 里不存在的消息，且调用方被迫处理不可能状态 |
| 13 | `ZoneId displayZone` | `Box<str>`，保存**构造时传入的原始 IANA 名**（如 `"Asia/Shanghai"`），仅用于 `Display`；解析结果单独存 `chrono_tz::Tz` | **见 1.7 —— 本项是 golden 的隐藏地雷**：`chrono_tz::Tz::Display` 输出的是偏移（`+08:00`），而 `ZoneId.toString()` 输出的是 ID 本身（`Asia/Shanghai`） | 直接存 `chrono_tz::Tz` 并在 `Display` 里打印：只要 `displayZone` 进入任何输出就立刻与 Java 不一致；`chrono::FixedOffset`：无法承载 DST 规则与 IANA 名 |
| 14 | `Instant.ofEpochMilli(ms).atZone(zone)` | `DateTime<Utc>::from_timestamp_millis(ms)` → `.with_timezone(&tz)` → `DateTime<Tz>` | `with_timezone` 是「同一时刻换时区」，与 `atZone` 语义一一对应；`DateTime<Tz>` 自带 tzdata 规则 | 手工 `Utc + offset`：会丢失历史 DST 与 1901 年前的 `+08:05:43` 怪偏移（见 1.7） |
| 15 | `DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss")` | `format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", d.year(), d.month() as u32, d.day(), ...)` 或 `format("%Y-%m-%d %H:%M:%S")` | golden 只要求纯 ASCII 数字加 `-`/`:`/空格，手写格式化**零区域设置风险**；`%Y` 在 chrono 中就是四位数年份，与 `yyyy` 对 CE 年份等价 | 依赖 `%Y` 之外的 `%e`/`%b` 等区域相关符号：会随 locale 变化，基线不可控；`to_rfc3339()`：带 `T` 和 `+08:00`，直接错 |
| 16 | `IllegalArgumentException` | `enum LedgerError` + `thiserror::Error`，见第 2 节 | 需要**枚举变体**而不是单个 struct，因为四种入参错误的消息格式不同 | `Box<dyn Error>` / `anyhow::Error`：丢失可匹配的变体，违背「用 thiserror 定义具体错误类型」 |
| 17 | 构造器 `null` 校验 → IAE | `Ledger::new(zone_name: &str) -> Result<Self, LedgerError>`（变体 `InvalidDisplayZone`） | 保持 Java 的「构造期拒绝 null」纪律，但用 `Result` 而不是异常 | 传 `Option<&str>`：`None` 与 `Some("")` 又多一层组合，收益为零 |
| 18 | `computeIfAbsent(k, k -> new ArrayList<>()).add(e)` | `by_account.entry(k).or_default().push(entry)` | 一次哈希查找 + 原地扩展，无 clone、无临时 `Vec` | `let v = map.get_mut(); if none { insert }`：两次查找；`map.entry(k).or_insert_with(Vec::new)`：等价但多写了闭包 |
| 19 | `BigDecimal.ZERO` | `Cent(0)` | 与 Java 一样，**求和基准是 0**（不是 `Option::None`） | 用 `Option<Cent>` 做累加累：会把「账户存在但一条都没有」的路走偏 |
| 20 | `Entry`（`public static final class`） | `#[derive(Debug, Clone, PartialEq, Eq)] pub struct Entry { pub account_id: Box<str>, pub amount: Cent, pub epoch_millis: i64 }` + `impl Display` | 全字段不可变（`final`）→ Rust 默认不可变正好对应；`Display` 保留 `format!("{} {} @{}", id, amount, ms)` 的口径 | `#[derive]` 加 `Hash`：`i64` 与 `Cent` 都不需要哈希；加 `Default`：`epoch 0` + 空 id 是无意义状态 |
| 21 | `System.out.println("k=" + v)` | `println!` / `writeln!(stdout, ...)`，**逐行一一对应 golden** | 只需 12 行 `println!` 即可复现；不要引入日志框架（会加时间戳/级别前缀，直接破坏基线） | `tracing` / `log`：输出多出字段，字节不对齐 |
| 22 | `main(String[] args)` | `fn main() -> ExitCode` 或 `fn main()` + 内部 `run() -> Result<(), LedgerError>` | 让错误能向上冒泡到 `main` 输出到 stderr，同时不破坏主线 golden | `main` 里 `unwrap()`：违反全局禁令 |
| 23 | `catch (IllegalArgumentException e)` | `match ledger.record(...) { Err(e) => println!("err1={e}"), Ok(_) => unreachable-tree }` | 用 `match` 显式枚举 `Err` 分支，`Display` 即 golden 文本 | `if let Err(e) = ...`：可以，但 `match` 更能表达「这里必须走 Err」的意图；**绝不能**用 `unwrap_err()` 在主流程里 |

---

### 1.1 `BigDecimal` → 定点整数 `i64`（分）—— 明确结论

**结论：采用 `struct Cent(i64)`（1 分 = 1），彻底不引入 `rust_decimal`。**

论证分四步。

**第一步：本代码对 `BigDecimal` 的实际需求只有四类操作。**

1. 精确解析字面量：`"10.005"`、`"2.004"`、`"7.5"`、`"-0.01"`、`"1"`。
2. 量化到 2 位小数：`setScale(2, RoundingMode.HALF_UP)`。
3. 精确求和：`sum.add(e.amount)`。
4. 符号判断 + 无科学计数法输出：`signum()`、`toPlainString()`。

**没有任何小数位需求**（这一点是决定性的）。`BigDecimal` 的 `scale` 是无上限的：`10.005` 的 scale 是 3，`0.0000001` 的 scale 是 7。而本程序的**存储形态已被 73 行强制压到 scale = 2**。也就是说：Java 版用了一个任意精度小数类型，只用了它 `scale ≤ 2` 的子集。

**第二步：定点整数与 `BigDecimal` 在本程序的子集上完全同构。**

| 操作 | `BigDecimal`（scale ≤ 2） | `Cent(i64)` |
|---|---|---|
| 解析 `"12.01"` | `unscaled=1201, scale=2` | `1201` |
| `+` | `unscaled` 相加（scale 相同） | `i64` 加（`checked_add`） |
| 比较 `<= 0` | `signum() <= 0` | `v <= 0` |
| 量化到 2 位 | `setScale(2, HALF_UP)`（对已 scale = 2 的值是空操作） | 无需操作 |
| 输出 | `toPlainString()` | `format!("{}.{:02}", v.div_euclid(100), v.rem_euclid(100).abs()...)` |

差别只剩**解析**（必须做一次 HALF_UP 舍入把 3 位小数砍到 2 位）和**输出格式化**（整数部分 + `.` + 两位补齐）。这两处都是纯字符串/整数运算，可完全确定。

**第三步：`rust_decimal` 的语义不确定性，本程序用不上，却要为之负责。**

`rust_decimal` 是 `96 位尾数 + scale` 的十进制浮点（decimal64 风格），它**不实现任意精度**：位数熔断发生在 28~29 位有效数字。而 `setScale` 在 `BigDecimal` 里是**无精度上限**的，`round_dp` 才是 `rust_decimal` 的对应 API。也就是说，若改用 `rust_decimal`，就必须自己保证「不要走到 `round_dp(2)` 之外的代码路径」，否则仍要额外做一层防御。既然输入已被业务保证为「不超过 2 位小数」，`rust_decimal` 那份 96 位尾数和上下文舍入模式就是纯开销。

**第四步：可验证性。** 定点整数的每一步都是**机器整数运算**，跨平台结果唯一（`i64` 是定义良好的二进制补码）。`rust_decimal` 的进位依赖其内部实现，虽然稳定，但需要把「版本升级带来舍入行为变化」列为持续关注项。对于一个以「逐字节对齐 golden」为验收标准的重构任务，前者是更小的风险面。

**容量复核：** `i64::MAX = 9_223_372_036_854_775_807` 分 ≈ `92_233_720_368_547_758.07` 元（约 9.2 千兆元）。若单账户日增 100 万元，可支撑约 **253 亿年**。`checked_add` 每次兜底，溢出即 `LedgerError::AmountOverflow`，与 Java 的 `ArithmeticException` 分支一一对应且更早暴露。**结论：容量不是选 `rust_decimal` 的理由。**

**必须承认的取舍（如实记录，不要掩盖）：**

- 定点整数**只能承载 2 位小数**。若未来需求出现 4 位小数（如汇率、费率），必须改 `scale` 常量并重算所有边界，或改用 `rust_decimal`。因此在 `lib.rs` 里把 `const SCALE: u32 = 2` 定下来并在文档中标注「这是一个被写死的契约」。
- 定点整数**不具备 `BigDecimal` 的除法能力**。本程序没有除法，若后续加除法则需要显式的舍入实现。

### 1.2 `setScale(2, HALF_UP)` 的精确对应 —— 给出确定结论

**结论：`Cent::round_from_hundredths` 必须自己实现「远离零」的 HALF_UP；`rust_decimal::Decimal::round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)` 与 Java `HALF_UP` 等价；而 `MidpointAwayFromZero` 之外的任何策略（尤其 `Bankers` / `MidpointNearestEven`）都不等价。`f64::round` 与之不等价。**

逐条固定事实：

1. **Java `BigDecimal.ROUND_HALF_UP` 的定义是「向远离零的方向舍入」**，而非常见的「四舍五入到更大绝对值」这一口语说法。官方定义：*"Rounding mode to round towards "nearest neighbor" unless both neighbors are equidistant, in which case round up."* —— 这里的 "up" 特指 **away from zero**，所以严格说它是 **half-away-from-zero**。
   - `10.005.setScale(2, HALF_UP)` = `10.01`（正数，进位）
   - `-10.005.setScale(2, HALF_UP)` = `-10.01`（负数，**向更负的方向进位**，不是 `-10.00`）
   - `12.005.setScale(2, HALF_UP)` = `12.01`；同值走 `HALF_EVEN` 则得 `12.00`

2. **`rust_decimal` 的正确对应策略是 `MidpointAwayFromZero`，不是 `Bankers`**（`RoundingStrategy::Bankers` 对应 Java 的 `HALF_EVEN`，是最常见的误选）。`round_dp_with_strategy(2, MidpointAwayFromZero)` 对 `12.005` 得 `12.01`，对 `-12.005` 得 `-12.01`，与 Java 一致。
   - **`round_dp_with_strategy` 自身的行为**：它只处理**进制内**的尾数截断（额外位不足 1 个 ulp 时按策略进位），不会做上下文精度提升；对 `scale` 已 ≤ 2 的值是恒等变换。它**不做**任何 I/O 或 locale 相关处理。因此「用 `rust_decimal` + `round_dp_with_strategy(2, MidpointAwayFromZero)`」是可等价映射，但依然**不建议**为此引入依赖。

3. **`f64` 完全不等价，且有 golden 级别的反例。** 十进制 `2.004` 与 `10.005` 在二进制双精度里都无法精确表示：`10.005_f64` 的实际值约为 `10.004999999999999`,把它 `round` 到 2 位会得到 `10.00`，**直接击穿 `balanceA=12.01`**。任何用 `f64` 承载金额的写法在本任务中都是错的，不讨论「近似可行」。

4. **Rust `f64::round()` 的语义是 half-away-from-zero**，语义方向与 Java 的 HALF_UP 一致——但它作用于**整数位**，且因第 3 点而无法用于 2 位小数金额。这个点容易混淆：「语义对、载体错」，结论仍是不可用。

5. **正整数定点实现的等价性证明**：把 `10.005` 表示为「分」需要把千分位砍掉。设原始十进制文本的整数分为 `q`、第 3 位小数 `r`，则 HALF_UP 到分的规则恰为 `q + (r >= 5 ? ±1 : 0)`（`r` 与 `q` 同号，`r >= 5` 在 `r` 取 0..9 上等价于「距离更远的邻居」）。这与 `BigDecimal` 对正数 `q + (r >= 5)` 完全一致；对负数，`r` 通过绝对值处理即自动得到 away-from-zero 行为。**因此按绝对值取第 3 位、≥5 则绝对值 +1、最后恢复符号**，就是精确复刻。

遗留口径（必须锁定，不能含糊）：

- **解析阶段：3 位以上小数按 HALF_UP 舍入到分；入参字符串若出现超过 2 位小数，只接受能被 HALF_UP 复现的值；不拒绝，因为 Java 也不拒绝。** 例如 `"0.001"` → `0` 分，与 Java 一致（Java 里它是 `0.00`，因为 `signum()=1 > 0` 放行，舍入后为 `0.00`）。
- **自然输入格式：字符串解析。** 不引入 `serde`，只解析本程序出现的字面量格式（可选 `-`、整数部分、可选 `.` + 小数）。`BigDecimal("7.5")` 在 Java 记作 scale = 1，量化后是 `7.50`；定点整数里直接是 `750`，输出 `7.50`，一致。

### 1.3 `Map<String, List<Entry>>` + `ConcurrentHashMap` —— 明确结论

**结论：`HashMap<Box<str>, Vec<Entry>>`，放在 `Mutex<LedgerInner>` 内，不用任何并发容器。**

1. **`ConcurrentHashMap` 在 Java 版里是冗余的。** 它是线程安全的，但第 59 行的 `synchronized record` 已经让**所有写路径串行**；内层的 `ArrayList` 又根本不支持并发写。也就是说：这个 `ConcurrentHashMap` 只有在「有人绕开 `record` 从外部读写 map」时才有意义，而 `byAccount` 是 `private`。它属于「防御性但未兑现」的设计。
2. **并发结构会制造双锁。** 若 Rust 侧用 `DashMap` + 单独的 `Mutex<u64>` 管 `sequence`,则 `record` 的「取号 + 追加」不再是单一临界区——虽然本例中仍能保证序号唯一，但**序号与列表追加之间的相对顺序**在不同账户间会变得不确定，这恰好是 Java 版 `synchronized` 刻意避免的。忠实映射 > 表面上的并发度。
3. **`HashMap` 的迭代顺序不确定性在本程序里不泄漏。** 唯一的遍历点是 `totalEntries`（求和，与顺序无关）和确实没有其它遍历。所以**不需要**为确定性改用 `BTreeMap` 或 `IndexMap`。若后续新增「按账户列出明细」且需要稳定顺序，再换成 `BTreeMap`——现在按 YAGNI 保持 `HashMap`。
4. **锁粒度划分建议**：`record`（读-改-写）、`balance_of`（只读）、`total_entries`（只读）共用一把 `Mutex`。**不要**尝试「每个账户一把锁」：`sequence` 是全局的，天然是一个全局串行点，按账户拆锁会把原子性从「一条语句」拉长到「跨两把锁」，得不偿失。账本规模达到需要细粒度锁时，应该先重构掉全局 `sequence`。
5. `Vec<Entry>` 就是 `ArrayList<Entry>` 的一一对应：摊还 O(1) 追加、整数下标，无需 `LinkedList`（`LinkedList` 的局部性与内存开销在 Rust 里更差）。

### 1.4 `synchronized` → `Mutex` —— 明确结论

**结论：`std::sync::Mutex<LedgerInner>`，粗粒度、一把锁。**

- **为什么是 `Mutex` 不是 `RwLock`**：`RwLock` 的收益前提是「读远多于写」。本账本是写入型工作负载（`record` 是主路径），`balanceOf` / `totalEntries` 往往紧跟在写之后。`std::sync::RwLock` 还要面对写者饥饿与平台实现差异，收益为负。**若未来出现「大批量报表 + 极低写入」，再单独评估 `RwLock`——现在不换。**
- **为什么是一把锁**：Java 的 `synchronized` 锁定的是 `this`，`record` 全程在同一临界区里完成 `sequence` 自增与 `add`。拆成「`Mutex<sequence>` + `Mutex<HashMap>`」会让同一个 `record` 获取两把锁，改变「序号与插入的相对顺序」这一可观测语义，还引入多把锁的加锁顺序问题。
- **不做细粒度锁的核心判据**：`sequence` 是所有账户共享的单调计数器（第 46 行），任何「per-account 锁」都必须先把 `sequence` 单独保护起来，于是 `record` 仍要拿全局锁。**在全局计数器存在期间，细粒度锁是不可能有利可图的**。
- **`Mutex` 中毒（poisoning）**：`std::sync::Mutex::lock()` 返回 `Result`。**不要**用 `unwrap()` 抹平。约定（落地到 `impl Ledger` 的私有辅助函数）：`self.inner.lock().unwrap_or_else(|p| p.into_inner())`——持有中毒锁说明有别的线程 panic 了，但账本数据结构本身没有「已损坏」的不变式（只有 `HashMap` 与 `Vec` 的常规操作），恢复可用优于连锁 panic。**这条约定要写成注释，否则下一个维护者会用 `unwrap()`。**
- **`Send + Sync`**：`Ledger` 天然满足（`Mutex<HashMap<Box<str>, Vec<Entry>>>` 全字段 `Send`），可在 `Arc<Ledger>` 下跨线程共享，无需 `unsafe impl`。

### 1.5 `long` / `int` 的宽度与符号 —— 明确结论

**结论：`sequence: u64`；`epochMillis: i64`；`totalEntries() -> usize`。**

| 项 | Java | Rust | 差异与处置 |
|---|---|---|---|
| `sequence` | `long`（64 位有符号），只增 | `u64` | 语义上永不为负；`u64` 上限约 1844 亿亿次，实际不可能触及。`+= 1` 在 debug 下 panic、release 下回绕——**但 `u64` 的 2^64 次记录在物理上不可达，故不做 `checked_add`**；在注释里写明这一判断（与 `totalEntries` 的处置不同，见下） |
| `epochMillis` | `long`（64 位有符号），毫秒 | `i64` | 必须同宽同号：`epochMillis < 0` 是**正常校验分支**（golden `err3`），若用 `u64` 则 `-5` 在解析层就失败，消息与 golden 不同。`i64` 毫秒约 ±2.92 亿年，`chrono` 的 `from_timestamp_millis` 会对其中的极端值返回 `None`，转为 `LedgerError::TimestampOutOfRange` |
| `totalEntries()` | `int`（32 位有符号）**累加** | `usize` | **Java 这里是缺陷**：超过 `i32::MAX = 2_147_483_647` 条会静默回绕成负数。Rust 侧用 `usize`（64 位平台 64 位）使溢出在 64 位平台变为不可达；在 32 位平台 `usize` 仍是 32 位，故**建议对外返回值类型文档化为「平台相关，理论上不会溢出」**，或者更稳的做法是返回 `u64`（见下方取舍说明） |

取舍说明（不留「都可以」）：**`usize` 是惯用且足够，但若追求「跨 32 位平台也绝不回绕」，应返回 `u64`。本任务目标平台为 x86_64 Windows，`usize` 与 `u64` 在容量上等价，故选 `usize` 以贴合集合长度语义。** 这两种结论不矛盾——它们由平台宽度决定，而不是风格偏好。

### 1.6 `null` / `isEmpty()` 与 API 设计 —— 明确结论

**结论：`record` 的 `account_id` 用 `&str`，不用 `Option<&str>`。**

- **`&str` 是天生的「非 null」**。Java 的 `accountId == null || accountId.isEmpty()` 两条判据共用 `accountId must not be empty`，在 `&str` 下坍缩为一条 `account_id.is_empty()`，**输出文本天然一致**。
- **为什么不用 `Option<&str>`**：`None` 与 `Some("")` 在 Java 里是不可区分的（同一消息），用 `Option` 会诱导实现者写出第二个变体/第二条消息，制造出 golden 里不存在的输出差异。同时 `Option<&str>` 强制每个调用方写 `Some(...)`，把「非法状态」暴露给外部——恰好违背了 Rust 的「让非法状态不可表示」原则。
- **`amount` 同理**：`record(&mut self, account_id: &str, amount: Cent, epoch_millis: i64)`。`amount: Cent` 已非 null；Java 的 `amount must not be null` 分支在 Rust 里**类型上不存在**，因此**不会产出也不需要**这条消息。**这点必须在代码评审中显式标注**：golden 里没有 `amount must not be null`，所以「丢掉该分支」不构成基线风险；但若有人为「对齐 Java」而人为加回一个 `Option<Cent>` 参数，反而是退步。
- **构造器**：`Ledger::new(zone_name: &str) -> Result<Self, LedgerError>`，`zone_name` 为空串或无法解析 → `LedgerError::InvalidDisplayZone`，`Display` 文本为 `displayZone must not be null`（保留 Java 原消息，因为这是同一个失败原因；解析失败时用 `displayZone must not be null` 会误导，故**结论：解析失败单独用变体**，见第 2 节的 `InvalidDisplayZone { name: String }`）。*权衡记录：Java 的 `ZoneId.of` 失败会抛 `ZoneRulesException`（不是 IAE），且 golden 未覆盖该路径，因此 Rust 侧把「空/无法解析」合并进一个可诊断变体是更优的解。*
- **大小写 / 哈希**：`accountId` 的相等性是 `String.equals`，**区分大小写**。Rust `Box<str>` / `&str` 的 `Eq`/`Hash` 同为逐字节区分大小写，一致。**不要**为了「更安全」引入 `to_lowercase()` 规范化。

### 1.7 时间类型映射与 tzdata 依赖 —— 明确结论（含 golden 地雷）

**结论：`chrono` + `chrono-tz`（启用 `clock` 可选、**必须**启用 `chrono-tz` 的 `filter-by-regex` 关闭版本/或直接用默认全量 tzdata）。`displayZone` 在结构体里以 `Box<str>` 存原文 + `chrono_tz::Tz` 存解析结果，两者都保留。**

| Java | Rust |
|---|---|
| `java.time.ZoneId` | `chrono_tz::Tz`（枚举，编译期内置 IANA 数据库） |
| `java.time.Instant` | `chrono::DateTime<chrono::Utc>` |
| `Instant.atZone(zone)` | `.with_timezone(&tz)` → `DateTime<Tz>` |
| `java.time.ZonedDateTime` | `chrono::DateTime<chrono_tz::Tz>` |
| `DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss")` | `datetime.format("%Y-%m-%d %H:%M:%S").to_string()` 或手写 `format!` |

**关键点 1：tzdata 来源不同。** Java 的 `ZoneId.of("Asia/Shanghai")` 依赖 JDK 内置的 tzdb（由 `jdk-25` 内的 `tzdb.dat` 提供，随 JDK 升级）。Rust 里 `chrono-tz` **把 tzdb 编译进二进制**（一个生成的 `&'static` 表），不依赖宿主机 `/usr/share/zoneinfo`、不依赖 Windows 注册表、也不依赖 `TZ` 环境变量。**因此「交叉编译到没有 tzdata 的环境会 panic」这一常见说法，在 `chrono-tz` 方案下不成立**：tzdata 在编译期已经固化。真正会 panic 的是：
- 使用 `chrono::Local`（读宿主机本地时区设置，在无 tz 数据的环境返回 `UTC` 或 panic 视 feature 而定）；
- 运行期从 `TZ` 环境变量或 `/usr/share/zoneinfo` 解析（如 `ZoneInfo::from_path`）。
**结论：只使用 `chrono_tz::Tz` 常量枚举，绝不读宿主机时区。** 「`Asia/Shanghai` 需要 tzdata」在 Java 里是 JDK 自带即可，在 Rust 里是**编译期固化**——这才是准确的表述。
- 附带事实：Windows 的 tz 数据库只记录 `Asia/Shanghai` 从 1949-05-28 起的 `+08:00` 规则（更早是 `+08:05:43`，以及 1940–1949 的 DST 规则 `Shang`）。`chrono-tz` 内置的是完整 IANA 历史。本 golden 只用 2025 年，无差异；但只要有人用 1948 年的时间戳做回归测试，两者就会出现分歧。**建议在测试里显式标注「只验证 1970 年之后的行为」**。

**关键点 2（真正的坑）：`ZoneId.toString()` vs `chrono_tz::Tz::Display`。**

Java：

```java
ZoneId.of("Asia/Shanghai").toString()  // => "Asia/Shanghai"
```

Rust：

```rust
let tz: chrono_tz::Tz = "Asia/Shanghai".parse().unwrap();
format!("{tz}")  // => "+08:00"   ← 不是 "Asia/Shanghai"！
```

`chrono_tz::Tz` 的 `Display` 实现输出的是**当前时刻的偏移量**（`+08:00`），而不是 IANA 名。`Tz` 的 `name()` / `strum` 式枚举名或者 `Debug` 才拿得到 `Asia/Shanghai`。当前 golden 没有打印 `displayZone`，所以**不会立刻炸**；但任何「打印账本配置」「错误消息里回显时区」的后续功能都会在不知不觉中改变输出。**结论：结构体里同时保留 `zone_name: Box<str>`（构造入参原文）与 `zone: chrono_tz::Tz`（解析结果），任何 `Display`/错误消息都用 `zone_name`。** 这是把 Java 的 `ZoneId.toString()` 语义原样搬过来的唯一可靠方式。

**关键点 3：`Instant.ofEpochMilli` 的舍入。** Java 的 `ofEpochMilli` 是**精确**的（毫秒 → 秒 + 纳秒），不丢精度。`DateTime::from_timestamp_millis` 同为精确毫秒。**不要**用 `from_timestamp_secs(ms / 1000)`——那会对负毫秒做截断而非向下取整，且丢掉毫秒。本程序 `epochMillis` 已通过 `< 0` 校验，所以负数路径不可达，但仍应使用 `_millis` 版本。

---

## 2. 错误类型设计

### 2.1 设计原则

1. **每条错误消息必须逐字节复现 Java 的 `getMessage()`**，因为 golden 依赖它（`err1` / `err2` / `err3`）。
2. **`Display` 文本就是 gold text**，不经过任何前缀/后缀装饰（`thiserror` 的 `#[error("...")]` 天然如此，但**绝不能**在 `Display` 里加 `"LedgerError: "` 这类前缀）。
3. **区分「Java 有对应异常」与「Rust 新增防御」**：前者是兼容契约（字节必须一致），后者是加固项（可以自定义措辞）。**本任务中只有 3 条消息出现在 golden 里，它们属于兼容契约；`displayZone must not be null` 属于「Java 有但未进 golden」的兼容项；其余为加固项。**

### 2.2 `LedgerError` 枚举草案

| 变体 | 触发条件（Java 对应） | `Display` 文本（**逐字节**） | golden |
|---|---|---|---|
| `EmptyAccountId` | 60 行，`null` 或 `isEmpty()` | `accountId must not be empty` | `err1` |
| `NonPositiveAmount { amount: String }` | 66 行，`signum() <= 0` | `amount must be positive: {amount}` | `err2` |
| `NegativeEpochMillis { value: i64 }` | 69 行，`< 0` | `epochMillis must not be negative` | `err3` |
| `InvalidDisplayZone { name: String }` | 49 行 `null`；或 Rust 侧解析失败 | `displayZone must not be null`（空/未给出时）／`displayZone is not a valid IANA zone: {name}`（解析失败时） | 无 |
| `AmountOverflow` | Rust 加固：`checked_add` 溢出（Java 对应 `ArithmeticException`，但 Java 因 `BigDecimal` 不会溢出金额） | `amount overflow: balance exceeds supported range` | 无 |
| `SequenceOverflow` | Rust 加固：`u64` 耗尽 | `sequence exhausted` | 无 |
| `TimestampOutOfRange { value: i64 }` | Rust 加固：`from_timestamp_millis` 返回 `None` | `epochMillis out of representable range: {value}` | 无 |

**关于 `NonPositiveAmount` 的 payload 必须是 `String` 而不是 `Cent`（极其关键）：**

`err2` 文本是 `amount must be positive: -0.01`。这里的 `-0.01` 来自 `amount.toPlainString()`，即**原始未量化的值**。考虑 `-0.001`：Java 会输出 `amount must be positive: -0.001`（3 位小数），而若 Rust 先把入参舍入成 `Cent(0)` 再格式化，就会得到 `0.00`——**消息不一致，且 `signum() = -1` 与舍入结果 `0` 的组合会让「先校验后舍入」与「先舍入后校验」产生不同判定**。结论：

- **必须保留入参的原始十进制文本**，用它（不是 `Cent`）填充 payload。
- **校验顺序必须是：解析成本地结构 → 用原始符号判断 `signum() <= 0` → 通过后再 HALF_UP 量化成 `Cent`**，与 Java 第 66 行 → 第 73 行的顺序严格一致。
- 若入参是构造出的 `Cent`（Rust 内部调用），payload 用 `Cent` 的格式化文本（统一为 2 位小数）即可，因为 Java 的对应路径同样只会得到 scale 合法的字符串。

**关于 `err3` 的 payload**：Java 的消息**不含数值**（`epochMillis must not be negative`），所以 Rust 变体即便携带 `value: i64` 也**绝不能在 `Display` 里输出它**。这条纪律值得写进代码注释，否则很容易「顺手加上 `: {value}`」。

**关于 `EmptyAccountId`**：无 payload。因为 `None` 与 `Some("")` 的消息相同，不需要携带任何信息。

**逐字节复现验证：**

| golden 行 | 期望 | `Display` 产出 | 结论 |
|---|---|---|---|
| `err1=accountId must not be empty` | `accountId must not be empty` | 字面量，无插值 | ✅ 恒等 |
| `err2=amount must be positive: -0.01` | `amount must be positive: -0.01` | `format!("amount must be positive: {}", raw)`，`raw = "-0.01"` | ✅（要求解析层保留原文） |
| `err3=epochMillis must not be negative` | `epochMillis must not be negative` | 字面量 | ✅ |

**`source()` / 错误链**：本枚举**不应**实现 `std::error::Error::source()` 返回非 `None` 的内容——本程序没有下层错误需要串联（解析错误已在变体里表达）。若未来引入 `serde`/`io`，再把对应的 `#[source]` 字段加上。`#[from]` 用在 `InvalidDisplayZone` 上会把 `chrono_tz::ParseError` 的消息带进来，**这会破坏我们自定的措辞**，因此**结论：`InvalidDisplayZone` 不用 `#[from]`，改为在构造点显式 `map_err`，把原始错误文本嵌入 `name` 或丢弃**。

---

## 3. 语义风险清单

| # | 风险点 | Java 行为 | 朴素 Rust 写法会怎么错 | 正确做法 |
|---|---|---|---|---|
| 1 | **HALF_UP 等价性** | `ROUND_HALF_UP` = half-**away-from-zero**；`10.005 → 10.01`，`-10.005 → -10.01`，`12.005 → 12.01` | 用 `round()`（看似也是 half-away）但作用在 `f64` 上：`10.005_f64 ≈ 10.004999…`，得 `10.00`，**`balanceA` 直接变成 `12.00`**；或选 `rust_decimal` 的 `MidpointNearestEven`/`Bankers` 策略：`12.005 → 12.00` | 定点整数 + 按绝对值取第 3 位、`>= 5` 则绝对值 +1、恢复符号（见 1.2）。**禁止 `f64` 参与金额计算** |
| 2 | **舍入发生在入账处，求和后不再产生新的舍入** | `balanceA=12.01` 的成因是 `10.005` 在 73 行先量化为 `10.01`、`2.004` 量化为 `2.00`，求和得 `12.01`；88 行的 `setScale(2)` 是**空操作** | ① 保留 3 位小数求和后只舍入一次：`10.005 + 2.004 = 12.009 → 12.01`（**本例巧合相同**），但换组数据即分叉：`0.005` 与 `0.005` 两条 → Java `0.01 + 0.01 = 0.02`，一次性舍入 `0.010 → 0.01`，**差 1 分**；② 只按 2 位精度求和却用「求和后 HALF_UP」的推理来写代码，会让读者误以为顺序无关 | **在 `record` 内、入账前量化到分**（与 Java 73 行一一对应）；`balance_of` 的求和只是整数加法，末尾的「再量化」可以省略但**必须写注释说明它已是恒等变换** |
| 3 | **`signum()` 检查在量化之前** | `0.001` 判为正、放行、随后存储为 `0.00` | 先量化成 `Cent` 再判 `<= 0`：`0.001 → 0` 被拒成 `NonPositiveAmount`，**行为与 Java 分叉**（Java 会接受！） | 校验用**原始符号**，量化只用于存储。与 #2 的顺序强绑定 |
| 4 | **`int` 累加溢出** | `int total` 超过 `2_147_483_647` 静默回绕为负 | 照抄 `i32` 且用 `+=`：debug 下 panic、release 下回绕成负数，`total=-…` 输出 | 用 `usize`（64 位平台不可达）；若坚持保留 `i32` 语义，则必须在文档中说明「这是 Java 缺陷的忠实复刻」，**本任务选择修正为 `usize`**，因为 golden 只验证 `total=3` |
| 5 | **时区需要 tzdata** | `ZoneId.of("Asia/Shanghai")` 用 JDK 内置 tzdb，无需宿主机文件 | 用 `chrono::Local` 或读 `/usr/share/zoneinfo`：在精简容器/交叉编译产物里 `Local` 退化为 UTC 或直接 panic，`time=` 变成 `2025-01-01 00:00:00` 的「看起来对」或 `2024-12-31 16:00:00` 的明错 | 用 `chrono_tz::Tz`（tzdata **编译期固化**）；**绝不**用 `Local`；不用环境变量决定时区 |
| 6 | **`ZoneId` 的字符串形态** | `ZoneId.of("Asia/Shanghai").toString()` = `"Asia/Shanghai"` | 直接 `format!("{}", tz)` → `"+08:00"`；`format!("{:?}", tz)` → `Tz(Asia__Shanghai)` 之类的实现细节 | 结构体保留入参原文 `Box<str>`，一切对外文本用它（见 1.7 关键点 2） |
| 7 | **`ZERO` vs `Option` 的三态** | 账户不存在 / 账户存在但 0 条 → **都是** `Optional.empty()` → `<none>`；一旦有至少 1 条，即使净额为 0 也返回 `Some(ZERO)` → 打印 `0.00` | 用 `Cent` + `0` 哨兵：`balanceZ` 打印成 `0.00` 而不是 `<none>`，**`balanceZ=<none>` 失败**；或反过来用 `Option<Cent>` 表示「没有条目」却在有 0 条目内混用，导致 `balanceB` 正确但 `balanceA` 空桶时错 | `balance_of -> Option<Cent>`：**先查 key 是否存在**，不存在即 `None`；存在则求和（空 `Vec` 的 `sum` 为 `Cent(0)`，自然得到 `Some(0.00)`） |
| 8 | **`epochMillis = 0` 是合法值** | 只拒 `< 0`；golden 靠 `record("B-9", 7.5, 0L)` 产出 `seq3=3` / `balanceB=7.50` | 把 0 当「未设置」：拒绝该条记录 → 缺 `seq3`、`balanceB=<none>`、`total=2`，**4 行 golden 同时崩** | 只用 `< 0` 做校验；不要引入 `Option<i64>` 表示「无时间」 |
| 9 | **校验顺序（err 优先级）** | accountId → amount 非空 → amount 正值 → epochMillis | 把 `epochMillis` 提到最前（「先校验便宜的」这种直觉优化）：`record("A-1", -0.01, -5)` 会报 `epochMillis`，而 Java 报 `amount`。golden 的三条 err 恰好**各只违反一条**，所以顺序颠倒在 golden 上**测不出来**，是典型的「测试全绿但语义已错」 | 严格按 Java 60→63→66→69 的顺序写 `if` 链；在测试里**补一组多重违规**的用例（如 `("", -1, -5)` 必须报 `accountId`），把这个顺序钉死 |
| 10 | **`accountId` 不做 `trim()`** | `" "` 是合法 id | 「顺手」加 `trim().is_empty()`：`" "` 被拒，Java 会接受——虽不进 golden，但改变了 API 契约 | 只用 `is_empty()`；不加 `trim` |
| 11 | **消息里的原始数字** | `-0.01` 来自 `toPlainString()`，未量化 | payload 用 `Cent` 格式化：`"0.00"`；或 `f64` 的 `-0.01` 经 `%g` 变成 `-0.010000` | payload 保留解析时的原始十进制规范文本（`-0.01`），见 2.2 |
| 12 | **金额溢出** | `BigDecimal.add` 无精度上限，永不溢出 | `i64` 裸 `+`：debug panic、release 回绕成负数，`balanceA` 变负 | `checked_add(...).ok_or(LedgerError::AmountOverflow)`（输入解析同理用「分 × 100 + 余数」的 `checked_mul`/`checked_add`） |
| 13 | **`sequence` 先增后取** | `++sequence` → 首条返回 `1` | 用 `self.sequence; self.sequence += 1`（后增）→ `seq1=0` | 先 `+= 1` 再读；或 `{ self.sequence += 1; self.sequence }` |
| 14 | **`Mutex` 中毒** | 无此概念 | `lock().unwrap()`——违反 `unwrap()` 禁令，且一个线程 panic 会让整个账本永久不可用 | `lock().unwrap_or_else(|p| p.into_inner())` + 注释说明 |
| 15 | **`7.5` 的输出形态** | `setScale(2)` → `7.50` | `Display` 里用 `{:?}` 或省掉小数尾巴 → `7.5`；或 `f64` + `{:.2}` 恰好对但是运气 | `format!("{}.{:02}", int_part, abs_cents % 100)`，**必须补零** |
| 16 | **输出通道与尾部换行** | `System.out.println` = `\n`（Linux/macOS）；**Windows 上 `println` 也是 `\n`，不经 CRLF 转换**（Java 的 `System.lineSeparator()` 只影响 `printf("%n")`，不影响 `println`） | 若 golden 比对按「行」做并 strips `\r\n`，无所谓；但若逐字节 diff，`println!` 在 Windows 输出 `\n`（Rust 的 `println!` 也固定 `\n`），**两端一致**。**风险不在换行，而在有人用 `print!` 手工拼 `\r\n`** | 统一用 `println!`；若基线用 `>` 重定向比较，注意 PowerShell 的 `Out-File` 默认 UTF-16/CRLF 转换，比较前用 `[IO.File]::ReadAllText` 读回 |

---

## 4. 模块拆分建议

### 4.1 推荐结构

```text
rust-out/account-ledger/
├── Cargo.toml            # [package] name = "account-ledger"; edition = "2021"
├── src/
│   ├── lib.rs            # 库根：pub mod 声明 + 顶层文档 + 重新导出（pub use）
│   ├── money.rs          # Cent 新类型：解析、HALF_UP 量化、checked_add、Display
│   ├── error.rs          # LedgerError + thiserror，Display 文本即 golden 契约
│   ├── ledger.rs         # LedgerInner / Entry / Ledger（Mutex 封装全部账本逻辑）
│   └── main.rs           # 可执行入口：仅复现 12 行 golden 输出
└── tests/
    └── golden.rs         # 端到端：跑 main 的纯函数版，断言 12 行逐字节相等
```

（若担心多 crate 目录被 lead 的整体流水线视为「超范围」，则退化为单 crate：`src/main.rs` + `src/lib.rs`，模块仍按 `money` / `error` / `ledger` 拆分。本文档的结论是**先给库、再给二进制**，因为 Step 3 的校验计划需要能被 `tests/` 直接引用。）

### 4.2 为什么这样拆

| 模块 | 职责 | 拆的理由 |
|---|---|---|
| `money.rs` | `Cent` 的**全部**不变量：如何解析、如何 HALF_UP、如何格式化、如何相加 | 金额是本任务唯一致命语义区（风险 #1/#2/#3/#12/#15 全在这里）。把它隔离成无 IO、无锁、纯函数的模块，才能用单元测试穷举舍入边界（`x.xx5` 正负、0.001、`i64` 极值），而不必启动整个账本 |
| `error.rs` | 错误变体 + `Display` 文本 | 这些文本是**对外契约**（golden）。单独成文件便于评审 diff：任何人改动 `error.rs` 的字符串都必须被视为「破坏基线」的高危变更，code review 时一眼可见 |
| `ledger.rs` | `Entry`、`LedgerInner`、`Ledger`（含 `Mutex`） | 并发与状态机的唯一所在地。`Mutex` 只在 `Ledger` 的公开方法里出现，`LedgerInner` 的所有方法都是 `&mut self`/`&self`，**天然可单线程单测**（避开锁与线程调度带来的不确定性） |
| `lib.rs` | 只做模块声明与 `pub use` | 让 `main.rs` 与 `tests/` 共享同一入口；避免 `main.rs` 里堆业务逻辑导致无法测试 |
| `main.rs` | 12 行 `println!` 的**一次性**编排 | 让它薄到不可能出错。**任何 `if`/`match` 之外的逻辑都不该出现在 `main.rs`**；错误处理用 `match` 转 `errN=` 文本 |
| `tests/golden.rs` | 端到端字节比对 | Step 3 的验收点。**库 + 测试的形态让 golden 可以在 `cargo test` 里跑，而不必每次 `cargo run` 再手工 diff** |

**依赖清单（最小化）**：`chrono`（`default-features = false`, `features = ["std", "clock"]`——其实本程序不需要 `clock`，**结论：不启用 `clock`**，只用 `from_timestamp_millis` 与 `with_timezone`）、`chrono-tz`（默认全量 tzdb；**不要**开 `filter-by-regex` 之外的裁剪，那会让 `Asia/Shanghai` 解析失败）、`thiserror`。**不引入**：`rust_decimal`、`anyhow`、`serde`、`log`/`tracing`、`once_cell`。

### 4.3 `unwrap()` 禁令的例外写法

**全局纪律：`src/` 下（尤其是 `money.rs` / `ledger.rs` / `main.rs`）零 `unwrap()`、零 `expect()`、零 `panic!`。** 校验手段：在 `src/lib.rs` 顶部加 `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]`，让编译期就挡住。

**测试代码中的例外（仅限 `#[cfg(test)]` 与 `tests/` 目录）**：

1. **允许用 `expect`，禁止用 `unwrap`。** 理由：`expect` 会在失败时把**导致失败的那句话**打出来，而 `unwrap` 只给出行号与 `called Option::unwrap()`。对 golden 比对这类"失败要能一眼看懂"的场景，`expect` 是唯一可接受的形式。
2. **每条 `expect` 必须写明它在断言什么**，而不是写 `expect("failed")`。示范（措辞就是规范）：
   - `let ledger = Ledger::new("Asia/Shanghai").expect("Asia/Shanghai is a valid IANA zone");`
   - `let seq = ledger.record("A-1", d("10.005"), 1_735_660_800_000).expect("10.005 is a positive amount on a valid account id");`
   - `let bal = ledger.balance_of("A-1").expect("A-1 has entries after the record above, so balance must be Some");`
3. **测试里也不允许用 `expect` 掩盖「本该被测出的错误」**：例如 `record("", ...)` 的用例**必须**用 `let err = ...expect_err("empty account id must be rejected")`，用 `expect_err` 而非断言 `is_err()`，这样才能同时锁住 `Display` 文本。
4. **`expect` 只允许出现在「测试自身的前置搭建」上**；对**被测行为**的断言必须用 `assert_eq!` 比较完整字符串，而不是靠 `expect` 顺带放过。
5. **`tests/golden.rs` 里禁止 `unwrap`**：其失败信息应直接是「expected vs actual 的第 N 行」，用 `assert_eq!(expected_lines, actual_lines)` 整体比较（`Vec<String>` / `&str` 逐行），让 diff 可读。

---

## 5. 决策汇总（供 Step 2 直接执行）

1. 金额：`Cent(i64)`，**不用 `rust_decimal`、绝不用 `f64`**；HALF_UP = 远离零，负数同样进位；量化发生在 `record` 内、校验之后。
2. 余额：`balance_of -> Option<Cent>`；「键不存在」→ `None`，「键存在」→ 求和（空桶 = `Some(Cent(0))`）。
3. 并发：`Mutex<LedgerInner{ sequence: u64, by_account: HashMap<Box<str>, Vec<Entry>> }>`，一把粗粒度锁；中毒恢复用 `unwrap_or_else(|p| p.into_inner())`。
4. 错误：`thiserror` 枚举，**3 条文本逐字节等于 golden**；`NonPositiveAmount` 携带**原始十进制文本**；`NegativeEpochMillis` 携带值但**不打印**。
5. 时间：`chrono::DateTime<Utc>` + `chrono_tz::Tz`（tzdata 编译期固化，不用 `Local`）；时刻解析用 `from_timestamp_millis`；结构体额外保留 `zone_name: Box<str>` 以复刻 `ZoneId.toString()`。
6. 整数：`sequence: u64`（先增后取）、`epoch_millis: i64`、`total_entries() -> usize`。
7. `record` 签名：`fn record(&mut self, account_id: &str, amount: &str, epoch_millis: i64) -> Result<u64, LedgerError>`（金额以字符串入参，才能在错误消息里保留原始文本；若 Step 2 选择先用 `Cent::parse` 拿 `(Cent, raw_symbol_state)` 二元组也可以，但**原始文本必须活到校验之后**）。
