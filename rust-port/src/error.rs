//! 错误类型模块。
//!
//! 对应关系（Java → Rust）：
//! * `IllegalArgumentException` → [`LedgerError`]（一个具体枚举，而非动态字符串）。
//! * 提示词要求用 `thiserror` 派生 `Display` + `std::error::Error`。
//!   本工程因 crates.io 不可达而采用 **std-only**，所以手写这两个 trait——
//!   语义与 `#[derive(thiserror::Error)]` 完全等价：`Display` 输出即为 Java 的
//!   `e.getMessage()`，因此 `err1=..` / `err2=..` / `err3=..` 三行才能逐字节对齐。
//! * `std::error::Error` 提供 `source()`，用于以后包装 IO 等下层错误；
//!   当前所有变体都是叶子错误，`source()` 返回 `None`（默认实现）。

use std::fmt;

/// 账本操作失败的原因。
///
/// 每个变体都携带产生这条消息所需的上下文，消息文本与 Java 源码逐字一致，
/// 这样调用方无需再拼接字符串，也不会出现「消息与错误类型脱节」的问题。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerError {
    /// `AccountLedger(ZoneId)` 构造时 zone 为 null —— 对应 Java 的
    /// `IllegalArgumentException("displayZone must not be null")`。
    ///
    /// Rust 侧用 `Option<TimeZone>` 显式表达「可能为 null」，由调用方在构造前
    /// 转成 `None`；由于 `Ledger::new` 签名直接接收 `TimeZone`，正常情况下
    /// 不会产生该错误，保留它是为了与 Java 构造器的契约一一对应。
    NullDisplayZone,

    /// `accountId` 为 null 或空串。
    ///
    /// 注意：Java 判断的是 `accountId == null || accountId.isEmpty()`，
    /// 空串的 `isEmpty()` 与 `""`、以及 `""` 之外的空白字符（例如 `" "`）
    /// 在 Java 中 **不会** 被拒绝，因此 Rust 侧同样只在 `is_empty()` 时拒绝，
    /// 不做 `trim()`——这是一处容易「顺手优化导致语义漂移」的点。
    EmptyAccountId,

    /// `amount` 为 null。Rust 用 `Option<&str>` 表达（见 `Ledger::record`），
    /// `None` 即触发此错误。
    NullAmount,

    /// 金额非正数（`<= 0` 都拒绝，包括 0.00）。
    ///
    /// `formatted` 保存 `amount.toPlainString()` 的结果，保证消息里的数字
    /// 是**原始书写的十进制文本**（例如 `-0.01` 而非 `-0.010`），与 Java 一致。
    NonPositiveAmount {
        /// `amount.toPlainString()` 的结果，用于拼出与 Java 完全一致的消息。
        formatted: String,
    },

    /// 时间戳为负。Java 用 `long`，Rust 用 `i64`，值域相同。
    NegativeEpochMillis {
        /// 触发本次错误的原始毫秒值。
        ///
        /// **注意**：该值不进入 `Display`（Java 的消息里不含数值），
        /// 仅用于结构化匹配与诊断日志。
        epoch_millis: i64,
    },

    /// 金额文本无法解析为十进制字面量。
    ///
    /// 对应 Java 中 `new BigDecimal(text)` 抛出的 `NumberFormatException`。
    /// 与 [`Self::AmountOverflow`] 分开是必要的：前者是「输入格式错误」（调用方
    /// 传了 `"abc"`），后者是「数值超出定点范围」（输入格式合法但太大），
    /// 两者对调用方的修复动作完全不同，归并会丢失可诊断性。
    MalformedAmount {
        /// 触发本次错误的原始输入文本（可能包含任意字符，仅用于诊断）。
        input: String,
    },

    /// 定点金额超出 `i64` 可表示范围。
    ///
    /// 这是 **Rust 相对 Java 的必要差异**：Java 的 `BigDecimal` 是任意精度，
    /// 不会溢出；而本工程用 `i64` 表示「分」（约 ±9.2e16 元，即 9223 万亿），
    /// 一旦存储量超过该上限就必须显式失败，而不是静默回绕（debug 下 panic、
    /// release 下 UB 级语义错误）。溢出点用 `checked_mul` / `checked_add` 捕获。
    AmountOverflow,

    /// 累加余额时超出 `i64` —— 与 [`Self::AmountOverflow`] 同理，对应
    /// Java 中 `BigDecimal.add` 永不溢出的部分。
    BalanceOverflow,

    /// 条目计数超出 `usize`/`i32` 范围。
    ///
    /// Java 的 `totalEntries()` 用 `int` 累加，条目数超过 `Integer.MAX_VALUE`
    /// 会静默溢出成负数（源码注释已标明这是「溢出风险点」）。
    /// Rust 侧**不复刻这个 bug**，而是让计数为 `usize` 并在超限时报错——
    /// 属于「修复而非对齐」的显式决策，已在 README 记录。
    CountOverflow,
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 这些字符串与 Java 的 e.getMessage() 严格一致，是 golden 输出的组成部分，
        // 修改任何一处都会破坏逐字节对齐。
        match self {
            Self::NullDisplayZone => f.write_str("displayZone must not be null"),
            Self::EmptyAccountId => f.write_str("accountId must not be empty"),
            Self::NullAmount => f.write_str("amount must not be null"),
            Self::NonPositiveAmount { formatted } => {
                write!(f, "amount must be positive: {formatted}")
            }
            Self::NegativeEpochMillis { epoch_millis } => {
                // Java 的消息里不含实际数值（只写 "must not be negative"），
                // 因此这里也必须忽略 epoch_millis，不能顺手把值打出来。
                let _ = epoch_millis;
                f.write_str("epochMillis must not be negative")
            }
            // 注意：Java 侧该分支抛 NumberFormatException，消息形如
            // `Character array is missing "e" notation...`，属于 JDK 内部措辞，
            // 不属于本程序的兼容契约（golden 未覆盖），故此处用自有措辞。
            Self::MalformedAmount { input } => {
                write!(f, "amount is not a valid decimal literal: {input}")
            }
            Self::AmountOverflow => f.write_str("amount is out of the supported range (fixed-point cents, i64)"),
            Self::BalanceOverflow => f.write_str("balance is out of the supported range (fixed-point cents, i64)"),
            Self::CountOverflow => f.write_str("entry count is out of the supported range"),
        }
    }
}

impl std::error::Error for LedgerError {}

/// 便捷别名：本 crate 对外暴露的通用结果类型。
pub type LedgerResult<T> = Result<T, LedgerError>;

#[cfg(test)]
mod tests {
    use super::*;

    /// Display 文本必须与 Java 的 getMessage() 完全一致。
    #[test]
    fn display_matches_java_messages() {
        assert_eq!(
            LedgerError::NullDisplayZone.to_string(),
            "displayZone must not be null"
        );
        assert_eq!(
            LedgerError::EmptyAccountId.to_string(),
            "accountId must not be empty"
        );
        assert_eq!(
            LedgerError::NullAmount.to_string(),
            "amount must not be null"
        );
        assert_eq!(
            LedgerError::NonPositiveAmount {
                formatted: "-0.01".to_owned()
            }
            .to_string(),
            "amount must be positive: -0.01"
        );
        assert_eq!(
            LedgerError::NegativeEpochMillis { epoch_millis: -5 }.to_string(),
            "epochMillis must not be negative"
        );
    }

    /// 消息中不含数值：Java 的负数时间戳消息是固定文本。
    #[test]
    fn negative_epoch_message_never_contains_value() {
        let msg = LedgerError::NegativeEpochMillis {
            epoch_millis: -123456,
        }
        .to_string();
        assert!(!msg.contains("123456"), "消息不应包含具体数值: {msg}");
    }

    /// 错误类型可装入 Box<dyn Error>，证明 std::error::Error 实现可用于 ? 传播。
    #[test]
    fn usable_as_std_error() {
        let boxed: Box<dyn std::error::Error> = Box::new(LedgerError::AmountOverflow);
        assert_eq!(
            boxed.to_string(),
            "amount is out of the supported range (fixed-point cents, i64)"
        );
        assert!(boxed.source().is_none(), "叶子错误不应有 source");
    }
}
