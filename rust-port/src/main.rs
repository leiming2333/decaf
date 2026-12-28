//! 演示入口。逐行复刻 Java `AccountLedger.main(String[])` 的输出。
//!
//! 输出的每一行都必须与 Java 程序的 golden 基准**逐字节一致**：
//!
//! ```text
//! seq1=1
//! seq2=2
//! seq3=3
//! balanceA=12.01
//! balanceB=7.50
//! balanceZ=<none>
//! time=2025-01-01 00:00:00
//! total=3
//! err1=accountId must not be empty
//! err2=amount must be positive: -0.01
//! err3=epochMillis must not be negative
//! ```
//!
//! 与 Java 的差异仅在于**错误处理方式**：Java 用 `try/catch` 捕获
//! `IllegalArgumentException` 后打印 `e.getMessage()`；Rust 用
//! `Result` 的 `map_err` 把 [`LedgerError`] 转成「消息文本」再打印，
//! 避免在演示入口里引入 `unwrap()` 或 `panic!`。

use account_ledger::{Ledger, LedgerResult, TimeZone};

/// 演示用的固定时间戳，与 Java 完全一致，保证 `time=` 行可比对。
const TS_2025_01_01: i64 = 1_735_660_800_000;
/// `TS_2025_01_01 + 1 小时`（Java 里未用于输出，但保留以说明数据来源）。
const TS_2025_01_01_PLUS_1H: i64 = 1_735_664_400_000;

/// 程序入口。返回 `ExitCode` 以便在错误时给出非零退出码。
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            // 只在非预期失败时走这里（演示流程本身不预期失败）。
            eprintln!("unexpected failure: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// 执行演示流程，逐行打印 golden 输出。
///
/// # Errors
/// 记账、查询等操作返回错误时向上传播（对应 Java 里未被 catch 的异常）。
fn run() -> LedgerResult<()> {
    let ledger = Ledger::new(TimeZone::AsiaShanghai);

    // ---- Java: ledger.record("A-1", new BigDecimal("10.005"), 1735660800000L) ----
    let seq1 = ledger.record("A-1", Some("10.005"), TS_2025_01_01)?;
    println!("seq1={seq1}");

    // ---- Java: ledger.record("A-1", new BigDecimal("2.004"), 1735664400000L) ----
    let seq2 = ledger.record("A-1", Some("2.004"), TS_2025_01_01_PLUS_1H)?;
    println!("seq2={seq2}");

    // ---- Java: ledger.record("B-9", new BigDecimal("7.5"), 0L) ----
    let seq3 = ledger.record("B-9", Some("7.5"), 0)?;
    println!("seq3={seq3}");

    // ---- 余额：Optional.map(toPlainString).orElse("<none>") ----
    println!("balanceA={}", render_balance(&ledger, "A-1")?);
    println!("balanceB={}", render_balance(&ledger, "B-9")?);
    // Z-0 从未记账 → 对应 Java 的 Optional.empty() → "<none>"
    println!("balanceZ={}", render_balance(&ledger, "Z-0")?);

    // ---- 时间格式化 ----
    println!("time={}", ledger.format_time(TS_2025_01_01));

    // ---- 条目总数 ----
    println!("total={}", ledger.total_entries()?);

    // ---- 三条失败用例：Java 用 try/catch 打印 getMessage()，Rust 用 map_err ----
    println!("err1={}", error_message(ledger.record("", Some("1"), 0)));
    println!(
        "err2={}",
        error_message(ledger.record("A-1", Some("-0.01"), 0))
    );
    println!(
        "err3={}",
        error_message(ledger.record("A-1", Some("1"), -5))
    );

    Ok(())
}

/// 渲染余额：`Some(money)` → 两位小数文本；`None` → `<none>`。
fn render_balance(ledger: &Ledger, account_id: &str) -> LedgerResult<String> {
    Ok(match ledger.balance_of(account_id)? {
        Some(money) => money.to_fixed_string(),
        None => "<none>".to_owned(),
    })
}

/// 把 `Result` 里的错误取出展示文本（对应 Java `catch` 里的 `e.getMessage()`）。
///
/// 用 `Result::unwrap_or_else` 而非 `unwrap()`：即使逻辑上不可能成功分支，
/// 也返回一个明确文本而不是 panic。
#[must_use]
fn error_message(result: LedgerResult<u64>) -> String {
    result.map_or_else(|err| err.to_string(), |seq| format!("unexpected success seq={seq}"))
}

#[cfg(test)]
// 这是**测试模块**：提示词允许测试用带说明的 `expect("...")` 代替 `unwrap()`。
// 但 `src/main.rs` 是 binary crate 根，`#![cfg_attr(test, allow(...))]` 在 crate 根
// 只对 `not(test)` 生效的写法不适用，且 clippy 的 `--all-targets` 会把 bin 的
// 测试模块也检查一遍。故在此模块内精确豁免 `expect_used`：
// 业务代码（本文件测试模块之外）仍然严禁 `expect()`。
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use account_ledger::LedgerError;

    /// `render_balance` 对不存在的账户必须给 `<none>`，不能给 `0.00`。
    #[test]
    fn render_balance_distinguishes_missing_from_zero() {
        let ledger = Ledger::new(TimeZone::AsiaShanghai);
        assert_eq!(
            render_balance(&ledger, "Z-0").expect("查询应成功"),
            "<none>"
        );

        // 记入正文金额后，账户存在 → 必须不是 <none>。
        ledger.record("ZERO", Some("0.01"), 0).expect("记账应成功");
        assert_eq!(
            ledger.balance_of("ZERO").expect("查询应成功").map(|m| m.to_fixed_string()).as_deref(),
            Some("0.01")
        );
    }

    /// 演示流程必须产出完整的 11 行 golden，且逐字节相等。
    ///
    /// 这是**端到端**断言：直接比较 `run()` 的语义产物，
    /// 防止某个中间实现漂移而单元测试仍全绿。
    #[test]
    fn demo_sequence_matches_golden() {
        let ledger = Ledger::new(TimeZone::AsiaShanghai);
        let mut lines = Vec::new();

        // 三笔记账
        let seq1 = ledger.record("A-1", Some("10.005"), TS_2025_01_01).expect("首笔记账应成功");
        lines.push(format!("seq1={seq1}"));
        let seq2 = ledger
            .record("A-1", Some("2.004"), TS_2025_01_01_PLUS_1H)
            .expect("第二笔记账应成功");
        lines.push(format!("seq2={seq2}"));
        let seq3 = ledger.record("B-9", Some("7.5"), 0).expect("第三笔记账应成功");
        lines.push(format!("seq3={seq3}"));

        // 余额三态
        lines.push(format!("balanceA={}", render_balance(&ledger, "A-1").expect("查询应成功")));
        lines.push(format!("balanceB={}", render_balance(&ledger, "B-9").expect("查询应成功")));
        lines.push(format!("balanceZ={}", render_balance(&ledger, "Z-0").expect("查询应成功")));

        // 时间与总数
        lines.push(format!("time={}", ledger.format_time(TS_2025_01_01)));
        lines.push(format!("total={}", ledger.total_entries().expect("计数应成功")));

        // 三条错误
        lines.push(format!("err1={}", error_message(ledger.record("", Some("1"), 0))));
        lines.push(format!("err2={}", error_message(ledger.record("A-1", Some("-0.01"), 0))));
        lines.push(format!("err3={}", error_message(ledger.record("A-1", Some("1"), -5))));

        let expected = [
            "seq1=1",
            "seq2=2",
            "seq3=3",
            "balanceA=12.01",
            "balanceB=7.50",
            "balanceZ=<none>",
            "time=2025-01-01 00:00:00",
            "total=3",
            "err1=accountId must not be empty",
            "err2=amount must be positive: -0.01",
            "err3=epochMillis must not be negative",
        ];
        assert_eq!(lines, expected, "演示产物必须与 golden 逐行一致");
    }

    /// `error_message` 在成功时返回可识别的兜底文本，而不是 panic。
    #[test]
    fn error_message_handles_success_branch() {
        assert_eq!(
            error_message(Ok(7)),
            "unexpected success seq=7",
            "演示入口不允许 panic，成功分支也要有明确文本"
        );
        assert_eq!(
            error_message(Err(LedgerError::EmptyAccountId)),
            "accountId must not be empty"
        );
    }
}
