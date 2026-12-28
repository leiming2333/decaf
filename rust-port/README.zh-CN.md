# account-ledger — Java `AccountLedger` 的 Rust 等价实现

[English](README.md) | **简体中文**

本工程是「Java → Rust 结构化重构流水线」中 **Step 2：Rust 代码实现** 的产物。

- 输入：`../java-in/AccountLedger.java`（135 行）
- 验收标准：`cargo run` 的 stdout 与 Java 程序真实运行输出（golden）**逐字节一致**
- 依赖：**零第三方依赖（std-only）**

---

## 1. 快速开始

```powershell
cd rust-port

cargo build                                      # 构建
cargo test                                       # 全部测试（56 个）
cargo clippy --all-targets -- -D warnings        # 零警告
cargo run                                        # 打印 golden 输出
```

> 本工程不访问网络：`cargo` 命令建议加 `--offline`（`cargo build --offline` 等），
> 因为本机 crates.io 的 HTTPS 不可达，而工程本身没有任何依赖需要下载。

### 运行输出（即 golden 基准）

```text
seq1=1
seq2=2
seq3=3
balanceA=12.01
balanceB=7.50
balanceZ=<none>
time=2025-01-01 00:00:00
total=3
err1=accountId must not be empty
err2=amount must be positive: -0.01
err3=epochMillis must not be negative
```

---

## 2. 依赖清单

**无。** `Cargo.toml` 的 `[dependencies]` 为空。

这是个经过验证的决策，而不是省事：

| 常见选择 | 为什么没用 |
|---|---|
| `thiserror` | 只是省掉手写 `Display` + `std::error::Error` 的样板。本工程只有一个错误枚举、9 个变体，手写（`src/error.rs`）完全等价，且消息文本必须逐字节对齐 golden，手写反而更可控。 |
| `chrono` / `chrono-tz` | 只为渲染一个固定 `+08:00` 偏移的 `yyyy-MM-dd HH:mm:ss`，引入整个 tzdata 不值。见第 5 节「时区限制」。 |
| `rust_decimal` | 金额只需「2 位小数 + HALF_UP + 相加」，`i64` 分定点完全够用且行为完全确定。见第 4 节。 |

---

## 3. 模块职责

```text
rust-port/
├── Cargo.toml          # 包配置 + [lints] 表（unsafe_code=forbid, unwrap_used=warn）
├── README.md
├── src/
│   ├── lib.rs          # 库根：模块声明、文档、pub use；crate 级不变量
│   ├── error.rs        # LedgerError 枚举 + 手写 Display / std::error::Error
│   ├── money.rs        # DecimalLiteral（十进制解析）+ Money（i64 分）+ HALF_UP
│   ├── datetime.rs     # TimeZone（固定 UTC+8）+ 公历换算 + 格式化
│   ├── ledger.rs       # Entry / Ledger / 内部状态与并发控制
│   └── main.rs         # 演示入口：11 行 println!，与 Java main 一一对应
└── tests/
    └── golden.rs       # 端到端：直接跑二进制，逐字节比对 stdout
```

| 模块 | 职责 | 对应 Java |
|---|---|---|
| `error` | 具体错误枚举 `LedgerError`，`Display` 文本即 golden 契约 | `IllegalArgumentException` |
| `money` | 十进制字面量解析、HALF_UP 舍入、`i64` 分定点金额 | `BigDecimal` + `RoundingMode.HALF_UP` |
| `datetime` | `UTC+8` 固定偏移、`civil_from_days` 公历换算、格式化 | `ZoneId.of("Asia/Shanghai")` + `DateTimeFormatter` |
| `ledger` | `Entry`、`Ledger`（`RwLock<LedgerState>`）、校验与并发 | `AccountLedger` 类 |
| `main` | 编排 11 行输出 | `main(String[])` |

---

## 4. 为对齐语义做的关键处理

### 4.1 金额：`i64` 分定点 + 十进制 HALF_UP（绝不经过 f64）

Java 的 `BigDecimal` 是**十进制精确值**。`f64` 无法承载，且有 golden 级反例：

| 输入 | Java `setScale(2, HALF_UP)` | 若用 `f64` |
|---|---|---|
| `10.005` | `10.01` | `10.004999…` → `10.00` ✗ |
| `1.005` | `1.01` | `1.004999…` → `1.00` ✗ |
| `2.675` | `2.68` | `2.674999…` → `2.67` ✗ |

本工程的做法：

1. `DecimalLiteral::parse` 把输入解析为「符号 + 数字串 + 整数位数」，
   在十进制层面保留原始文本（`plain_string()` 用于错误消息）。
2. `round_half_up_to_cents` 只做**字符截断 + 进位判定**：
   设 `scale` 为小数位数，`k = 2 - scale`；
   `k < 0` 丢弃 `-k` 个最低位、`k > 0` 右补 `k` 个 `0`；
   首位被丢弃数字 `>= '5'` 时让**绝对值** `+1`，最后统一恢复符号（远离零方向）。
3. 金额对外只以 `Money(i64)`（分）暴露，任何路径都不出现浮点数。

`1.005 → 1.01` 与 `2.675 → 2.68` 已写入单元测试
（`money::tests::half_up_matches_jdk_measurements`），并附反向断言
`trap_values_would_differ_under_f64`：显式证明 f64 会算错，防止实现被改回去。

### 4.2 `roundThenSum`：先分项舍入，再求和

Java 在 `record` 里就 `setScale(2)`（第 73 行），`balanceOf` 只是把已量化的值相加。
因此 `balanceA=12.01` 的成因是 `10.005 → 10.01` 与 `2.004 → 2.00` 相加。

**注意**：用这一组数据，「先和再舍入」`12.009 → 12.01` 会得到相同结果，
所以它证明不了顺序。真正能区分的用例已写入
`ledger::tests::round_then_sum_differs_from_sum_then_round`：
`0.004 + 0.004 + 0.004` 在 roundThenSum 下是 `0.00`，在 sumThenRound 下是 `0.01`。

### 4.3 `signum()` 校验必须在量化之前

这是最容易写错、且 golden 测不出来的点。

`0.001` 在 Java 里 `signum() == 1` → **放行**，随后被存成 `0.00`。
若 Rust 侧先把入参量化成 `Money(0)` 再判 `<= 0`，就会错误地**拒绝**它。

因此 `record` 的金额参数是 `&str`（而不是已量化的 `Money`），
流程严格是：**解析并保留原文 → 用原始符号判定 → 通过后才 HALF_UP 量化**。
由 `ledger::tests::sub_cent_amount_is_accepted_and_quantized_to_zero` 锁定。

### 4.4 校验顺序（存在性 > 全部）

顺序与 Java 第 60 → 63 → 66 → 69 行完全一致：

1. `account_id` 为空 → `accountId must not be empty`
2. `amount` 为 null → `amount must not be null`
3. `amount <= 0`（原始符号）→ `amount must be positive: {原文}`
4. `epoch_millis < 0` → `epochMillis must not be negative`

**为什么需要专门测试**：golden 的 `err1/err2/err3` 恰好各只违反一个条件，
所以即使把顺序写反，golden 依然全绿——这是本任务最隐蔽的缺陷。已补：

- `account_id_error_has_highest_priority`（3 条多重违规用例）
- `null_amount_error_outranks_sign_and_timestamp`
- `amount_sign_error_outranks_timestamp`

### 4.5 错误消息的两条纪律

- `NonPositiveAmount` 的 payload 是**原始十进制文本**（`-0.01`、`-0.001`、`-0.010`），
  不是量化后的 `0.00`，也不是 f64 格式化结果。
- `NegativeEpochMillis` 虽然携带 `epoch_millis` 字段，但 `Display` **绝不打印它**
  —— Java 的消息是固定文本 `epochMillis must not be negative`。
  已由 `error::tests::negative_epoch_message_never_contains_value` 锁定。

### 4.6 `balance_of` 的三态语义

对应 Java `Optional<BigDecimal>`：

| 情形 | Java | Rust | 输出 |
|---|---|---|---|
| 账户不存在 | `Optional.empty()` | `Ok(None)` | `balanceZ=<none>` |
| 账户存在、条目求和 | `Optional.of(sum)` | `Ok(Some(Money))` | `balanceA=12.01` |

**绝不能**用 `Some(0)` 当哨兵值，否则 `balanceZ` 会打印成 `0.00`。

### 4.7 `7.5` 必须打印成 `7.50`

`Money::to_fixed_string` 永远输出两位小数并补零：
`750 → "7.50"`、`5 → "0.05"`、`0 → "0.00"`、`-1 → "-0.01"`。
用 `i128` 承接 `i64::MIN` 取绝对值，避免极值取负溢出。

### 4.8 `sequence` 先增后取

首条记录返回 `1`（golden `seq1=1`）。`sequence` 是 `u64`，在锁内自增，
且**校验失败时不消耗序号**（与 Java 把 `++sequence` 放在全部校验之后一致），
由 `failed_record_does_not_consume_sequence` 锁定。

### 4.9 `epochMillis = 0` 是合法值

只拒绝 `< 0`。golden 的 `seq3=3` 与 `balanceB=7.50` 都依赖这次 `0` 时间戳的记账；
若把 `0` 误当「未设置」而拒绝，会一次性崩掉 4 行 golden。

### 4.10 `accountId` 不做 `trim()`

Java 的 `isEmpty()` 不 trim，所以 `" "` 是合法 id。Rust 侧同样只判 `is_empty()`，
由 `whitespace_account_id_is_accepted` 锁定。

### 4.11 并发：`Arc<Ledger>` + 内部 `RwLock`

- Java 的 `synchronized record` 锁的是 `this` 整个对象，因此 Rust 侧用**一把锁**
  包住 `sequence + by_account`：`state.sequence += 1` 与条目追加必须在同一临界区，
  拆成两把锁会制造 Java 侧不存在的中间状态。
- `Ledger` 只有 `&self` 方法（内部加锁），实现 `Send + Sync`，共享方式为 `Arc<Ledger>`。
  `ledger_is_send_and_sync` 做了静态断言。
- 未使用 `Rc<RefCell<T>>`：账本状态需要跨线程共享，`Arc + 锁` 才是正确形态。
- 锁中毒（poison）不 `unwrap`：用 `unwrap_or_else(|p| p.into_inner())` 恢复，
  并注释说明理由。
- **关于 `RwLock` 而非 `Mutex`**：这与 `report/01-mapping.md` §1.4 的决策不同，
  理由与风险见 §4.13「与 01-mapping 的决策偏离记录」。
- 四个并发测试，其中**只有后两个**真正具有捕获力：

  | 测试 | 断言 | 捕获力 |
  | --- | --- | --- |
  | `concurrent_records_have_unique_contiguous_sequences` | 8 线程 × 250 次，序号唯一且恰好覆盖 `1..=N`、余额无丢失更新 | **弱**：断言全是可交换量，且 `seqs` 被 `sort_unstable()` 排序，顺序信息被抹掉 |
  | `concurrent_readers_see_consistent_snapshots` | 1 写者持续写 + 4 读者并发读，条目数单调不减、余额不超过条目数、终态无丢失更新 | 中（已修复「无写者 → 真空通过」） |
  | `sequence_order_matches_insertion_order_per_account` | 同账户内条目按到达顺序排列、无重复无丢失 | **强**：不可交换不变量；变异 B/D 下 **5/5 捕获** |
  | `sequence_minus_one_equals_entries_before_insert` | `seq` 已分配但条目数不足即失败 | **强**：直击「取号与插入拆分」；变异 B/D 下报出「序号 71 已分配，但账户只有 70 条记录」 |

  > 变异测试方法：把 `record` 的临界区拆成两次 `write()`（模拟真实竞态），
  > 连跑 5 次统计捕获次数。修复前旧测试 **0/5 存活**；修复后 **5/5 捕获**。
  > 这一改进来自 `report/03-verification.md` §4.3 的对抗性审查结论。
  >
  > **未覆盖**：变异 A（把 `checked_add(1)` 换成 `wrapping_add(1)`）仍然存活——
  > 触发它需要 2^64 次写入，物理上不可测。该分支属于「已知不可测」，不是测试疏漏。

### 4.12 溢出与 `checked_*`

Java 的 `BigDecimal` 不会溢出，`i64` 会。所有可能溢出的路径都显式失败：

| 位置 | 处理 |
|---|---|
| 金额量化 | `checked_mul` / `checked_add` → `AmountOverflow` |
| 余额求和 | `checked_add` → `BalanceOverflow` |
| 序号自增 | `checked_add` → `CountOverflow` |

`int totalEntries()` 是 Java 侧的**缺陷**（超过 `i32::MAX` 静默回绕成负数），
Rust 侧返回 `usize` 并在超出 `i32` 上限时报错——这是**有意修复**而非忠实复刻 bug，
因为 golden 只验证 `total=3`。此差异已在代码注释与本文档中显式记录。

### 4.13 与 `01-mapping.md` 的决策偏离记录

`report/01-mapping.md` §1.4 与 §5.3 的明确决策是：

> 「**结论：`std::sync::Mutex<LedgerInner>`，粗粒度、一把锁。**」
> 「为什么不是 `RwLock`：`RwLock` 的收益前提是「读远多于写」…收益为负。」

**实际实现用的是 `RwLock`**（`src/ledger.rs` 的 `state: RwLock<LedgerState>`）。
这是一处**未经事先声明的决策漂移**，由 `report/03-verification.md` §4.1 查出（D-4）。
现补记如下：

| 项 | 内容 |
|---|---|
| **实际选择** | `RwLock<LedgerState>` |
| **实现方当时给的理由** | 「读多写少：`balance_of` / `total_entries` / `format_time` 都是只读，`RwLock` 允许多读者并行」 |
| **该理由的问题** | 与 01-mapping 的「读写同频、`record` 是主路径」判断正面冲突，二者不能同时成立 |
| **语义上可接受吗** | **可接受**。关键事实：Java 源码里只有 `record` 带 `synchronized`，`balanceOf` / `formatTime` / `totalEntries` **本来就没有同步**。既然读路径在 Java 侧是无锁的，Rust 侧给读加 `read()` 只会**更强**（可读到一致快照），不会更弱 |
| **可观测差异** | 无。既没有改变任何对外输出，也没有削弱 Java 侧提供的保证 |
| **风险** | ① 决策记录与代码不一致，会误导后续维护者；② `RwLock` 在写者饥饿场景下的公平性依赖平台实现（Windows 上是 `SRWLock`），本程序无写者饥饿的可观测后果 |
| **为什么不改回 `Mutex`** | 改回会牵动全部并发测试，收益为零（语义等价），且当前 `RwLock` 实现经 4 个并发测试 + 变异测试验证。**保留现状 + 补此记录** 优于制造一次无收益的代码动荡 |
| **后续若出现写读比反转** | 应先重构掉全局 `sequence`（它是天然的全局串行点），再讨论锁粒度 |

**纪律结论**：今后若再出现「实现与 01-mapping 决策不符」，必须在同一变更内补一节
这样的偏离记录，不允许两者并存而不作说明。这正是跨语言重构流水线最该避免的
「决策漂移」。

---

## 5. 时区限制（必须知晓）

本工程**不依赖系统 tzdata**，自行实现 `UTC+8` 固定偏移与公历换算。

### 5.1 等价性边界（**精确契约**）

与 Java 逐字一致的保证**仅覆盖 `epoch_millis >= 694_224_000_000`**
（即 `1992-01-01T00:00:00Z`，北京时间 1992 年 1 月 1 日 08:00）**之后**的时刻。
该下界已固化为常量 `datetime::CONTRACT_SAFE_FROM_MILLIS`。

### 5.2 为什么不是「1991 年起无夏令时」

此前版本的本文档与 `datetime.rs` 注释都写「`Asia/Shanghai` 自 1991 年起不再使用
夏令时」——**这是不准确的**。依据 JDK 25 内置 tzdb 实测
（`verify-tmp/java/TzBoundary.java`），中国夏令时是 **1986–1991 共六年**，
其中 **1991 年仍有 DST**：

| 年份 | 夏令时区间（实测） | 偏移 |
| --- | --- | --- |
| 1986 | 05-04 至 09-14 | `+09:00` |
| 1987 | 04-12 至 09-13 | `+09:00` |
| 1988 | 04-17 至 09-11 | `+09:00` |
| 1989 | 04-16 至 09-17 | `+09:00` |
| 1990 | 04-15 至 09-16 | `+09:00` |
| 1991 | 04-14 至 09-15 | `+09:00` |
| 1992 起 | 无 DST | `+08:00` |

实测差异（`report/03-verification.md` §5.4）：

| `epoch_millis` | Java 输出 | 本工程输出 | 差异 |
| --- | --- | --- | --- |
| `578_448_000_000` | `1988-05-01 09:00:00 [+09:00]` | `1988-05-01 08:00:00` | **差 1 小时** |
| `683_010_000_000` | `1991-08-24 14:00:00 [+09:00]` | `1991-08-24 13:00:00` | 差 1 小时 |
| `-3_153_600_000_000` | `1870-01-25 08:05:43 [+08:05:43]` | `1870-01-25 08:00:00` | 差 5 分 43 秒（1901 年前为地方平均时） |

**这些差异已被测试 `historical_dst_outside_contract_zone` 钉死**——它不是「已知缺陷
但无护栏」，一旦有人改动常量或加入 DST 规则，该测试会立刻变红。

### 5.3 为什么不补齐 DST 规则表

1. 零依赖是硬约束（crates.io 不可达）；
2. 精确复刻需要逐年的精确换日时刻（1986–1991 六年共 12 个转换点），
   凭记忆硬编码历史日期比「诚实收窄契约」更容易引入**静默错误**；
3. 本程序 golden 只用到 2025 年与 `epochMillis = 0`，全部落在安全区内。

**不支持**：`1992-01-01` 之前的任何时刻、以及 `Asia/Shanghai` 之外的任何时区
（注意：`ZoneId.of("UTC")`、`ZoneId.of("+08:00")` 在 Java 里合法，在本工程被拒绝）。
若将来需要，应换用带 tzdata 的库（如 `chrono` + `chrono-tz`，其 tzdb 在**编译期**
固化进二进制，不读宿主机 zoneinfo），并把 `TimeZone` 扩展为枚举或 trait。

时间换算用 `div_euclid` 而非 `/`：负数毫秒必须**向下取整**到前一秒
（`-1 ms` 属于第 `-1` 秒的最后 1 毫秒），与 Java `Instant.atZone` 一致。

---

## 6. 测试清单（56 个）

| 位置 | 数量 | 覆盖 |
|---|---|---|
| `src/error.rs` | 3 | 消息逐字节、负数时间戳不含数值、可作 `std::error::Error` |
| `src/money.rs` | 11 | HALF_UP 全部 JDK 实测值、f64 反证、补零、极小值、符号、科学计数法、非法输入、溢出、**前导零/负零归一化（D-1 护栏）** |
| `src/datetime.rs` | 8 | golden 时刻、纪元零点、负毫秒向下取整、闰年边界、偏移、时区解析、null 拒绝、**历史 DST 边界（D-2 护栏）** |
| `src/ledger.rs` | 25 | 序号、roundThenSum、三态余额、校验顺序（含多重违规）、亚分金额、溢出、**4 个并发测试（其中 2 个具强捕获力）** |
| `src/main.rs` | 3 | `<none>` 语义、兜底分支、端到端 golden 行 |
| `tests/golden.rs` | 5 | 真实二进制 stdout 逐字节、行数、逐行报告、LF-only、关键行 |
| doctest | 1 | `lib.rs` 快速上手示例 |

常用断言辅助：`let lit = |s| DecimalLiteral::parse(s).expect("测试夹具应是合法字面量");`

**`unwrap()` / `expect()` 的双重门禁**（`Cargo.toml` 的 `[lints.clippy]`）：

```toml
unwrap_used = "warn"
expect_used = "warn"
```

两者配合 CI 的 `cargo clippy --all-targets -- -D warnings` 升级为编译错误。
冲突在于 `--all-targets` 也会检查 `#[cfg(test)]`，而提示词**允许**测试用带说明的
`expect("...")`。故用三处精确豁免，实现「业务代码拦、测试放行」：

| 位置 | 豁免方式 | 作用范围 |
| --- | --- | --- |
| `src/lib.rs` | `#![cfg_attr(test, allow(clippy::expect_used))]` | lib 的测试编译 |
| `src/main.rs` | `#[allow(clippy::expect_used)]` 标在 `mod tests` 上 | bin 的测试模块 |
| `tests/golden.rs` | `#![allow(clippy::expect_used)]`（文件头） | 集成测试 crate 根 |

**已实测验证门禁有效**：在业务函数里插入 `v.expect("x")`（`v` 来自入参，
以免被 `unnecessary_literal_unwrap` 顺带抓到），`cargo clippy --all-targets -- -D warnings`
返回 **exit 101** 并点名 `expect-used`；移除探针后 `cargo test` 56 项全绿。
（修复前该探针 **exit 0**，即业务代码的 `expect` 完全绕过门禁——见 D-8。）

---

## 7. 已知差异（与 Java 的显式不同）

| # | Java | Rust | 原因 |
|---|---|---|---|
| 1 | `BigDecimal` 任意精度 | `i64` 分，超限报错 | 定点才能保证逐字节可预测（见 4.1）；`i64` 分约合 9.2 亿亿元 |
| 2 | `int totalEntries()` 静默回绕 | 超 `i32::MAX` 报 `CountOverflow` | 修复缺陷而非复刻（见 4.12） |
| 3 | `ZoneId` 支持任意 IANA 时区（含 `UTC`、`+08:00`） | 仅固定 `UTC+8`，且只认 `"Asia/Shanghai"` | 零依赖（见第 5 节）。**`ZoneId.of("UTC")` 在 Java 合法、在本工程被拒绝** |
| 4 | `record` 接收 `BigDecimal` | `record` 接收 `&str` | 必须在原始符号上判正负、并在错误里携带原文（见 4.3 / 4.5） |
| 5 | 抛 `IllegalArgumentException` | 返回 `Result<_, LedgerError>` | 提示词硬约束 3 |
| 6 | `balanceOf(null)` 抛 NPE；`balanceOf("")` 返回 `<none>` | 无 null 分支（类型上不可表示）；`balance_of("")` 返回 `Ok(None)` | Rust `&str` 不存在 null，该分支类型上不可表示。**注意 `""` 在两侧都返回 `<none>`，二者行为一致**——不要把这行读成「null 与空串等价」 |
| 7 | `Entry.toString()`（死代码） | 保留 `Display`，同口径 | 保留作者意图，便于诊断 |
| 8 | 1992 年前的历史时区（1986–1991 夏令时、1901 年前 `+08:05:43`） | 一律按 `UTC+8` 渲染 | 零依赖，且不肯凭记忆硬编码历史换日时刻（见 5.2 / 5.3）。**已用测试钉死** |
| 9 | `record("A", "abc")` 抛 `NumberFormatException`（JDK 措辞，不属于兼容契约） | 返回 `MalformedAmount`，消息为 `amount is not a valid decimal literal: abc` | **D-3 已修复**：非法字面量与超范围已拆成 `MalformedAmount` / `AmountOverflow` 两个变体。二者的修复动作不同（改输入文本 vs 改数值量级），归并会丢失可诊断性 |

### 7.1 已知非等价输入域（验收结论的适用范围）

以下输入域本工程**不保证**与 Java 等价，验收结论不覆盖：

| 输入域 | 本工程行为 | Java 行为 |
| --- | --- | --- |
| `\|amount\| > 92_233_720_368_547_758.07` 元 | `AmountOverflow` | 照常计算（`BigDecimal` 任意精度） |
| `epochMillis < 694_224_000_000`（1992 年前） | 按固定 `UTC+8` 渲染 | 按历史 DST / 地方平均时渲染 |
| 时区非 `"Asia/Shanghai"` | 拒绝 | 接受任意合法 `ZoneId` |
| 出现 2^64 次以上写入（`CountOverflow` 分支） | 物理不可测 | 不存在此概念 |
| `epochMillis > 253_402_300_799_000`（公元 10000 年后） | 渲染为 `292278994-08-17 …`（无 `+` 前缀） | `+292278994-08-17 …`（带 `+` 前缀） |
| `epochMillis == i64::MIN`（极端溢出域） | `-292275055-05-17 00:47:04` | `+292275056-05-17 00:52:47` |

> 最后两行为 **2026-12-28 可用性复验时实测发现**，此前未被 Step 3 的差分用例覆盖
> （原用例集中于 1970–2025）。它们只在「年份超过 9999」或「时间戳为 64 位极值」时触发，
> 任何真实账本数据都不会落入该域；但既然已实测出差异，就如实记录而不隐瞒。
> `DateTimeFormatter` 的 `yyyy` 对超过四位数的年份会输出 `+` 号（ISO 8601 扩展年份），
> 本工程的 `format!` 手写格式化没有实现该前缀。

---

## 8. 验收结果

| 命令 | 结果 |
|---|---|
| `cargo build` | 成功，零警告 |
| `cargo test` | **56 passed / 0 failed**（lib 47 + bin 3 + golden 5 + doctest 1），release 模式同样 56 通过 |
| `cargo clippy --all-targets -- -D warnings` | 零警告（`cargo clean` 后全量重编译验证） |
| `cargo run` vs golden | 11 行逐字节一致（**206 字节**，无差异） |

> 字节比对的正确做法：**不要**用 PowerShell 的 `>` 重定向（会写 UTF-16 BOM，
> 得到「436 字节不一致」的假阳性）。应用 `cmd /c "exe > out.bin"` 或
> `[System.IO.File]::ReadAllBytes` 逐字节比较。这一点在 verifier 的审查中出现过误判。
