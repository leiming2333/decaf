# decaf

**Caffeine-free Java.**

A Java ledger's observable behaviour — `BigDecimal` HALF_UP rounding, `synchronized`
mutual exclusion, `Optional` three-state semantics, `ZoneId` formatting — rebuilt in
dependency-free Rust, verified **byte-for-byte** against the original Java program.

The name is the thesis: Java is coffee, `decaf` is coffee stripped of its defining
ingredient. Same taste, no runtime.

---

## What is in this repository

Two things, intentionally kept together:

| Part | Path | What it is |
|---|---|---|
| **The port** | `rust-port/` | A zero-dependency Rust crate (`account-ledger`) that reproduces a Java ledger exactly |
| **The method** | `report/`, `PROMPT.md` | The multi-agent refactoring pipeline that produced it, including its adversarial review |

The port is the artefact. The pipeline is the reusable part.

---

## Quick start

```powershell
cd rust-port

cargo run                                   # prints the 11-line / 206-byte golden baseline
cargo test                                  # 56 tests
cargo clippy --all-targets -- -D warnings   # gate: must be zero warnings
```

Use it as a library:

```rust
use account_ledger::{Ledger, TimeZone};

fn main() -> Result<(), account_ledger::LedgerError> {
    let ledger = Ledger::new(TimeZone::AsiaShanghai);
    let seq = ledger.record("A-1", Some("10.005"), 1_735_660_800_000)?; // seq == 1
    if let Some(balance) = ledger.balance_of("A-1")? {
        println!("{}", balance.to_fixed_string()); // "10.01"
    }
    Ok(())
}
```

**Amounts are passed as strings, not numbers.** This is deliberate: Java's `signum()`
check runs on the *original* value, so `0.001` is accepted and stored as `0.00`, and
error messages must echo the original text (`amount must be positive: -0.01`). Once
you convert to a number first, both behaviours become impossible to reproduce.

---

## Verification

Every claim below was re-run from a clean tree, in both `debug` and `release`.

| Gate | Command | Result |
|---|---|---|
| Build | `cargo build` | pass |
| Tests | `cargo test` | **56 passed / 0 failed** |
| Lint | `cargo clean && cargo clippy --all-targets -- -D warnings` | **zero warnings** |
| Behaviour | binary stdout vs `java-in/golden.txt` | **206 bytes identical**, matching SHA-256 |
| Reuse | external crate depending on it via `path` | compiles and runs |
| Docs | `cargo doc` | pass |

---

## The three traps worth knowing

These are the reasons a naive port fails while still passing its own tests.

### 1. `f64` silently corrupts money

Java `BigDecimal` rounds the *decimal* value; binary floating point rounds an approximation.
Measured against JDK 25: `1.005 → 1.01` and `2.675 → 2.68`. With `f64`, both come out one
cent short (`1.00`, `2.67`), and `balanceA` collapses from `12.01` to `12.00`. Amounts are
therefore `i64` cents throughout, with HALF_UP implemented as *half-away-from-zero*.

### 2. Validate the sign *before* quantising

`0.001` has `signum() == 1`, so Java accepts it and stores `0.00`. Quantise first and you
reject it — a silent behavioural fork that no golden line would catch.

### 3. Check order is invisible to a passing test suite

The three golden error lines each violate exactly one precondition. Reorder the checks and
**all 56 tests still pass** while the semantics are wrong. Only multi-violation cases
(e.g. `record("", "-0.01", -5)` must report `accountId`) pin the ordering down.

---

## A note on test quality

The concurrency tests originally passed under mutation testing without ever failing:
removing `checked_add`, splitting the critical section — all survived. The reason is that
every assertion compared **commutative** quantities (sorted sequence sets, counts, sums).

After adding a non-commutative invariant (`seq - 1 == entries before insertion`), the
split-critical-section mutant is caught 5 times out of 5.

> A passing test is not the same thing as an effective test.

---

## Known divergences from Java

Documented rather than hidden.

| Area | Java | This crate | Why |
|---|---|---|---|
| `totalEntries()` overflow | `int` silently wraps past 2^31 | `usize` + `CountOverflow` | Fixing a defect, not replicating it |
| Timezone history | Full IANA rules (China had DST 1986–1991) | Fixed `+08:00` | Contract narrowed to dates ≥ 1992-01-01 |
| Malformed amount | `NumberFormatException` | `MalformedAmount` variant | Separated from overflow for diagnosability |
| Concurrency primitive | `synchronized` (full exclusion) | `RwLock` (concurrent reads) | Semantically benign; deviation recorded in `rust-port/README.md` |
| Years beyond 9999 | `+292278994-08-17` | `292278994-08-17` | ISO 8601 extended-year sign not implemented |

---

## Repository layout

```text
.
├── LICENSE                   # MIT
├── PROMPT.md                 # the driving prompt, formalised
├── README.md                 # this file
├── java-in/                  # Java source + recorded golden output
├── report/
│   ├── 01-mapping.md         # Step 1: translation mapping (Chinese)
│   └── 03-verification.md    # Step 3: adversarial review (Chinese)
├── rust-port/                # Step 2: the crate
│   ├── README.md             # crate docs (English)
│   ├── README.zh-CN.md       # crate docs (Chinese)
│   ├── src/
│   └── tests/golden.rs
└── usability-check/          # external consumer proving the API is usable
```

`report/*.md` are working documents from the refactoring session and remain in Chinese.

---

## License

MIT — see [LICENSE](LICENSE).

---

# 中文说明

## 这是什么

把一个 Java 账本类的**可观测行为**——`BigDecimal` 的 HALF_UP 舍入、`synchronized` 互斥、
`Optional` 三态语义、`ZoneId` 时间格式化——用零第三方依赖的 Rust 重写，并与原 Java 程序
做**逐字节**比对验证。

名字就是论点：Java 是咖啡，`decaf` 是抽掉定义性成分的咖啡——同样的味道，不需要运行时。

## 快速开始

```powershell
cd rust-port

cargo run                                   # 输出 11 行 / 206 字节 golden 基准
cargo test                                  # 56 个测试
cargo clippy --all-targets -- -D warnings   # 门禁：必须零警告
```

**金额必须以字符串传入，不能传数字。** 因为 Java 的 `signum()` 校验作用于原始值：`0.001`
会被判为正数而放行、随后存成 `0.00`；并且错误消息要回显原始文本
（`amount must be positive: -0.01`）。先转成数字再传，这两件事都无法复现。

## 验收结果

`debug` 与 `release` 双模式实测：构建通过、**56 个测试全过**、`cargo clean` 后 clippy
**零警告**、二进制输出与 golden **206 字节完全相同**（SHA-256 一致）。

## 三个容易翻车的点

1. **`f64` 会静默算错金额**：实测 `1.005→1.01`、`2.675→2.68`，用浮点会各差一分，
   `balanceA` 直接崩成 `12.00`。故全程用 `i64` 分。
2. **校验符号必须在量化之前**：否则 `0.001` 会被错误拒绝，而 Java 是放行的。
3. **校验顺序错误测不出来**：三条错误消息各只违反一个条件，顺序写错后 56 个测试
   **仍然全绿**。必须用多重违规用例（如 `record("", "-0.01", -5)` 必须报 accountId）才能钉死。

## 一个关于测试的教训

并发测试原本在变异测试下**全部存活**——删掉 `checked_add`、拆开临界区都不报错。原因是断言比较的
全是**可交换量**（排序后的序号集合、条数、求和）。加入不可交换断言后，拆临界区的变异被 5/5 捕获。

> 测试通过，不等于测试有效。

## 与 Java 的已知差异

| 项 | Java | 本工程 | 原因 |
|---|---|---|---|
| `totalEntries()` 溢出 | `int` 超 2^31 静默回绕 | `usize` + `CountOverflow` | 修复缺陷而非复刻 |
| 时区历史 | 完整 IANA 规则（1986–1991 有夏令时） | 固定 `+08:00` | 契约收窄至 1992-01-01 起 |
| 非法金额文本 | `NumberFormatException` | `MalformedAmount` 变体 | 与溢出分离，便于诊断 |
| 并发原语 | `synchronized`（全互斥） | `RwLock`（多读并发） | 语义无害；偏离已记录 |
| 超过 9999 的年份 | `+292278994-08-17` | `292278994-08-17` | 未实现 ISO 8601 扩展年份符号 |

## 目录结构

```text
.
├── LICENSE                   # MIT
├── PROMPT.md                 # 固化的核心提示词
├── README.md                 # 本文件
├── java-in/                  # Java 源码 + 录制的 golden 输出
├── report/
│   ├── 01-mapping.md         # Step 1：翻译映射说明
│   └── 03-verification.md    # Step 3：对抗性审查报告
├── rust-port/                # Step 2：Rust 工程
│   ├── README.md             # 英文文档
│   ├── README.zh-CN.md       # 中文文档
│   ├── src/
│   └── tests/golden.rs
└── usability-check/          # 外部消费者，证明 API 可用
```

## 许可证

MIT，见 [LICENSE](LICENSE)。
