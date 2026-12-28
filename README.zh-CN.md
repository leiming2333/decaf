# decaf

[English](README.md) | **简体中文**

**无咖啡因的 Java。**

把一个 Java 账本类的**可观测行为**——`BigDecimal` 的 HALF_UP 舍入、`synchronized` 互斥、
`Optional` 三态语义、`ZoneId` 时间格式化——用零第三方依赖的 Rust 重写，并与原 Java 程序
做**逐字节**比对验证。

名字就是论点：Java 是咖啡，`decaf` 是抽掉定义性成分的咖啡——同样的味道，不需要运行时。

---

## 仓库里有什么

刻意放在一起的两件事：

| 部分 | 路径 | 说明 |
|---|---|---|
| **移植产物** | `rust-port/` | 零第三方依赖的 Rust crate（`account-ledger`），精确复现一个 Java 账本 |
| **方法论** | `report/`、`PROMPT.md` | 产出它的多智能体重构流水线，含对抗性审查记录 |

移植是成果，流水线是可复用的部分。

---

## 快速开始

```powershell
cd rust-port

cargo run                                   # 输出 11 行 / 206 字节 golden 基准
cargo test                                  # 56 个测试
cargo clippy --all-targets -- -D warnings   # 门禁：必须零警告
```

作为库使用：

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

**金额必须以字符串传入，不能传数字。** 这是刻意的：Java 的 `signum()` 校验作用于**原始值**，
所以 `0.001` 会被判为正数而放行、随后存成 `0.00`；并且错误消息要回显原始文本
（`amount must be positive: -0.01`）。先转成数字再传，这两件事都无法复现。

---

## 验收结果

以下每一项都在干净的工作树上重跑过，`debug` 与 `release` 双模式。

| 门禁 | 命令 | 结果 |
|---|---|---|
| 构建 | `cargo build` | 通过 |
| 测试 | `cargo test` | **56 通过 / 0 失败** |
| Lint | `cargo clean && cargo clippy --all-targets -- -D warnings` | **零警告** |
| 行为 | 二进制 stdout vs `java-in/golden.txt` | **206 字节完全相同**，SHA-256 一致 |
| 复用 | 外部 crate 以 `path` 依赖引用 | 可编译可运行 |
| 文档 | `cargo doc` | 通过 |

---

## 三个容易翻车的点

它们是「朴素移植看起来全绿、实则已经错了」的根源。

### 1. `f64` 会静默算错金额

Java 的 `BigDecimal` 舍入的是**十进制值**，二进制浮点舍入的是一个近似值。
对 JDK 25 实测：`1.005 → 1.01`、`2.675 → 2.68`。用 `f64` 两者都会各差一分
（`1.00`、`2.67`），`balanceA` 直接从 `12.01` 崩成 `12.00`。因此金额全程用 `i64` 表示「分」，
HALF_UP 实现为**远离零**方向舍入。

### 2. 校验符号必须在量化之前

`0.001` 的 `signum() == 1`，Java 因此接受它并存成 `0.00`。若先量化再判正负，它会被拒绝——
这是一条 golden 完全照不到的静默行为分叉。

### 3. 校验顺序对「能通过的测试」是隐形的

三条 golden 错误消息各只违反一个前提条件。把校验顺序调换，**56 个测试仍然全绿**，
但语义已经错了。只有多重违规用例（例如 `record("", "-0.01", -5)` 必须报 `accountId`）
才能把顺序钉死。

---

## 一个关于测试质量的教训

并发测试最初在变异测试下**从未失败**：删掉 `checked_add`、拆开临界区——全部存活。
原因是所有断言比较的**都是可交换量**（排序后的序号集合、条数、求和）。

加入不可交换的不变量（`seq - 1 == 插入前条目数`）之后，拆临界区的变异被 **5/5** 捕获。

> 测试通过，不等于测试有效。

---

## 与 Java 的已知差异

如实记录而非隐藏。

| 项 | Java | 本工程 | 原因 |
|---|---|---|---|
| `totalEntries()` 溢出 | `int` 超 2^31 静默回绕 | `usize` + `CountOverflow` | 修复缺陷而非复刻缺陷 |
| 时区历史 | 完整 IANA 规则（中国 1986–1991 有夏令时） | 固定 `+08:00` | 契约收窄至 1992-01-01 起 |
| 非法金额文本 | `NumberFormatException` | `MalformedAmount` 变体 | 与溢出分离，便于诊断 |
| 并发原语 | `synchronized`（全互斥） | `RwLock`（多读并发） | 语义无害；偏离已在 `rust-port/README.md` 记录 |
| 超过 9999 的年份 | `+292278994-08-17` | `292278994-08-17` | 未实现 ISO 8601 扩展年份符号 |

---

## 目录结构

```text
.
├── LICENSE                   # MIT
├── PROMPT.md                 # 固化的核心提示词
├── README.md                 # 英文文档
├── README.zh-CN.md           # 本文件（中文）
├── .gitattributes            # 锁定 golden.txt 为 LF，禁止任何换行转换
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

`report/*.md` 是重构过程的工作文档，保留中文。

---

## 许可证

MIT，见 [LICENSE](LICENSE)。
