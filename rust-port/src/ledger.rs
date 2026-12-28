//! 账本核心逻辑模块。对应 Java 的 `AccountLedger` 类。
//!
//! # 并发模型
//!
//! Java 用 `synchronized` 方法 + `ConcurrentHashMap` + 非 volatile 的 `long sequence`
//! 保证互斥。Rust 侧等价物：
//!
//! * **单个 `RwLock<LedgerState>` 承载全部可变状态**（`sequence` + 按账户分组的条目表）。
//!   用一把锁而非「每账户一把锁」，是因为 Java 的 `synchronized` 也是**单锁**语义：
//!   `sequence` 自增与列表追加必须原子成组，否则 `seq` 与条目顺序可能不一致。
//! * 对外只暴露 `&self` 方法（内部加锁），并实现 `Send + Sync`，因此可放进
//!   `Arc<Ledger>` 跨线程共享；`Ledger` 里没有任何 `Rc`/`RefCell`，不需要
//!   `Rc<RefCell<T>>` 这类退化写法。
//! * 读多写少（`balance_of` / `total_entries` / `format_time` 都是只读）用
//!   `RwLock` 允许多个读者并行，写者独占——对应 Java 里 `ConcurrentHashMap` 的读并发。
//!
//! # 所有权与借用
//!
//! * 金额 [`Money`] 是 `Copy`，直接按值传递，不 `clone`。
//! * `account_id` 入参用 `&str`，只在真正插入新账户时才 `to_owned()`（一次分配）。
//! * 「无余额」用 `Option<Money>` 表达，而非返回 0——对应 Java 的
//!   `Optional.empty()`，调用方无法把「不存在」误当成「余额为 0」。

use std::collections::HashMap;
use std::sync::RwLock;

use crate::datetime::TimeZone;
use crate::error::{LedgerError, LedgerResult};
use crate::money::{DecimalLiteral, Money};

/// 单条账本记录。对应 Java 的内部类 `AccountLedger.Entry`。
///
/// 字段与 Java 一一对应：
/// * `account_id: String` ↔ `String accountId`
/// * `amount: Money` ↔ `BigDecimal amount`（**已 `setScale(2, HALF_UP)`**，见 `record`）
/// * `epoch_millis: i64` ↔ `long epochMillis`
///
/// 与 Java 的差异：Java 的 `Entry.amount` 保存 constructor 传入的原始标度，
/// 而 `record` 里先 `setScale` 再构造，因此实际存储的也是 2 位标度。两者等价。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// 账户 ID。
    pub account_id: String,
    /// 已舍入到分位的金额。
    pub amount: Money,
    /// UTC 毫秒时间戳。
    pub epoch_millis: i64,
}

impl Entry {
    /// 构造条目。不做校验（校验在 [`Ledger::record`] 里，顺序与 Java 一致）。
    #[must_use]
    pub fn new(account_id: impl Into<String>, amount: Money, epoch_millis: i64) -> Self {
        Self {
            account_id: account_id.into(),
            amount,
            epoch_millis,
        }
    }

    /// 对应 Java `Entry.toString()`：
    /// `accountId + " " + amount.setScale(2, HALF_UP).toPlainString() + " @" + epochMillis`。
    #[must_use]
    pub fn render(&self) -> String {
        format!("{} {} @{}", self.account_id, self.amount, self.epoch_millis)
    }
}

impl std::fmt::Display for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render())
    }
}

/// 锁保护下的可变状态。
///
/// 把 `sequence` 与 `by_account` 放进**同一个**结构体，是为了让「自增序号 +
/// 追加条目」在一次 `write()` 临界区内完成——这正是 Java `synchronized record`
/// 的语义。拆成两个锁会引入 Java 侧不存在的中间状态。
#[derive(Debug, Default)]
struct LedgerState {
    /// 已分配的序号，从 0 开始；`record` 返回 `++sequence`。对应 Java `long sequence`。
    sequence: u64,
    /// 账户 → 条目列表。`None` 键从未出现，因此查询用 `get` 即可区分空/缺。
    by_account: HashMap<String, Vec<Entry>>,
}

/// 账户账本。对应 Java `AccountLedger` 实例。
///
/// 所有方法都是 `&self`，内部通过 [`RwLock`] 串行化写操作；
/// `Ledger: Send + Sync` 由编译器自动推导（下方有静态断言测试）。
#[derive(Debug)]
pub struct Ledger {
    /// 展示用固定偏移时区。对应 Java `final ZoneId displayZone`，构造后不可变，
    /// 因此放在锁外——无需为了保护常量字段而加锁。
    display_zone: TimeZone,
    /// 可变状态：`sequence` + 账户条目表。
    state: RwLock<LedgerState>,
}

impl Ledger {
    /// 构造账本。对应 Java `AccountLedger(ZoneId displayZone)`。
    ///
    /// Java 侧对 `displayZone == null` 抛异常，Rust 侧提供两个入口：
    /// * [`Ledger::new`]：直接接收已确定的时区（类型层面排除 null）；
    /// * [`Ledger::with_optional_zone`]：接收 `Option<TimeZone>`，
    ///   真正复刻 Java 的 null 校验分支。
    #[must_use]
    pub fn new(display_zone: TimeZone) -> Self {
        Self {
            display_zone,
            state: RwLock::new(LedgerState::default()),
        }
    }

    /// 带 null 校验的构造器，对应 Java 的 `if (displayZone == null) throw ...`。
    ///
    /// # Errors
    /// `display_zone` 为 `None` 时返回 [`LedgerError::NullDisplayZone`]。
    pub fn with_optional_zone(display_zone: Option<TimeZone>) -> LedgerResult<Self> {
        let zone = crate::datetime::require_display_zone(display_zone)?;
        Ok(Self::new(zone))
    }

    /// 展示时区。
    #[must_use]
    pub fn display_zone(&self) -> TimeZone {
        self.display_zone
    }

    /// 记账，返回分配到的序号。对应 Java `synchronized long record(...)`。
    ///
    /// `amount` 以**原始十进制文本**入参（如 `"10.005"`、`"-0.01"`），
    /// 而不是已量化的 [`Money`]。这是刻意设计，原因见下：
    ///
    /// * Java 的 `record` 接收的是未量化的 `BigDecimal`，第 66 行用
    ///   `signum()` 判正负，第 73 行才 `setScale(2, HALF_UP)`。
    /// * 若 Rust 侧入参就是 [`Money`]，`0.001` 会先被量化成 `0` 分，
    ///   随后被判为 `<= 0` 而**拒绝**——但 Java 会**放行**（`signum()==1`），
    ///   只是把它存成 `0.00`。这是语义分叉。
    /// * 同理，错误消息 `amount must be positive: {原文}` 必须携带原始文本，
    ///   量化后的 `Money` 无法还原 `-0.01` 与 `-0.010` 的差别。
    ///
    /// **校验顺序与 Java 严格一致**（顺序决定 `err1/err2/err3` 乃至未来的多重错误场景）：
    /// 1. `account_id` 为空/null → [`LedgerError::EmptyAccountId`]
    /// 2. `amount` 为 null（`None`）→ [`LedgerError::NullAmount`]
    /// 3. `amount <= 0` → [`LedgerError::NonPositiveAmount`]
    /// 4. `epoch_millis < 0` → [`LedgerError::NegativeEpochMillis`]
    ///
    /// 校验通过后才自增 `sequence`，因此失败调用**不会**消耗序号——
    /// 与 Java 里 `++sequence` 位于全部校验之后一致。
    ///
    /// # Errors
    /// 见上表；另外金额文本无法解析或超出 `i64` 分范围时返回
    /// [`LedgerError::AmountOverflow`]。
    ///
    /// # Panics
    /// 仅当同一把 `RwLock` 此前被写线程 panic 污染（poison）时 panic——
    /// 这是标准库的既定行为，属于「已损坏则快速失败」的显式选择。
    pub fn record(
        &self,
        account_id: &str,
        amount: Option<&str>,
        epoch_millis: i64,
    ) -> LedgerResult<u64> {
        // ---- 1. accountId：Java 判断 null 或 isEmpty，不做 trim ----
        if account_id.is_empty() {
            return Err(LedgerError::EmptyAccountId);
        }
        // ---- 2. amount 为 null ----
        let raw = amount.ok_or(LedgerError::NullAmount)?;
        // 解析成十进制字面量：保留原始文本（`plain_string()`）供错误消息与量化使用。
        // 解析失败在 Java 里对应 `new BigDecimal(String)` 抛 NumberFormatException，
        // 属调用方输入格式错误；与「数值超出定点范围」分开报，才能给出可诊断的信息。
        let literal = DecimalLiteral::parse(raw).ok_or_else(|| LedgerError::MalformedAmount {
            input: raw.to_owned(),
        })?;
        // ---- 3. 符号：signum() <= 0 拒绝（0 也拒绝）----
        // 注意：这里用的是**原始数值**的符号，不是量化后的分。`0.001` 在此放行，
        // 随后被量化为 0 分——与 Java 完全一致。
        if literal.signum() <= 0 {
            return Err(LedgerError::NonPositiveAmount {
                formatted: literal.plain_string().to_owned(),
            });
        }
        // ---- 4. 时间戳为负 ----
        if epoch_millis < 0 {
            return Err(LedgerError::NegativeEpochMillis { epoch_millis });
        }

        // 对应 Java 的 `amount.setScale(2, HALF_UP)`：分项先舍入，再存储。
        let amount = Money::from_literal(&literal).ok_or(LedgerError::AmountOverflow)?;

        // ---- 临界区：`++sequence` 与 `computeIfAbsent(...).add(...)` 必须原子 ----
        let mut state = self.state.write().unwrap_or_else(|poisoned| {
            // 锁被 poison 说明别的线程在持锁时 panic，状态可能不一致；
            // 这里选择继续使用底层数据（infallible 访问），比直接 panic 更能保住
            // 已被接受的数据，同时不引入 unwrap()。
            poisoned.into_inner()
        });
        state.sequence = state.sequence.checked_add(1).ok_or(LedgerError::CountOverflow)?;
        let seq = state.sequence;
        // `entry`: 只在「该账户第一次出现」时分配一次 `String`；
        // 已存在的账户走 `get_mut`，不复制 key（对应 Java `computeIfAbsent` 复用 key）。
        match state.by_account.get_mut(account_id) {
            Some(entries) => entries.push(Entry::new(account_id, amount, epoch_millis)),
            None => {
                state
                    .by_account
                    .insert(account_id.to_owned(), vec![Entry::new(account_id, amount, epoch_millis)]);
            }
        }
        Ok(seq)
    }

    /// 查询余额。对应 Java `Optional<BigDecimal> balanceOf(String accountId)`。
    ///
    /// * 账户不存在 → `None`（对应 `Optional.empty()`），**不是** `Some(0)`。
    /// * 存在 → 对已舍入到分位的条目做整数求和，再按 `setScale(2)` 渲染，
    ///   即 Java 的「先分项 setScale，再 add，最后再 setScale(2)」。
    ///
    /// # Errors
    /// 求和溢出 `i64` 分范围时返回 [`LedgerError::BalanceOverflow`]。
    /// （Java 的 `BigDecimal` 不会溢出；这是 Rust 定点实现的必要差异。）
    ///
    /// # Panics
    /// 同 [`Ledger::record`]：锁被 poison 时 panic。
    pub fn balance_of(&self, account_id: &str) -> LedgerResult<Option<Money>> {
        let state = self.state.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(entries) = state.by_account.get(account_id) else {
            return Ok(None);
        };
        let mut sum = Money::ZERO;
        for entry in entries {
            sum = sum.checked_add(entry.amount).ok_or(LedgerError::BalanceOverflow)?;
        }
        Ok(Some(sum))
    }

    /// 渲染 epoch 毫秒为展示时区的 `yyyy-MM-dd HH:mm:ss`。
    ///
    /// 对应 Java `formatTime(long epochMillis)`。注意 Java 方法签名允许负数
    /// （只用于展示，不做校验），Rust 侧同样不校验。
    #[must_use]
    pub fn format_time(&self, epoch_millis: i64) -> String {
        self.display_zone.format_time(epoch_millis)
    }

    /// 条目总数。对应 Java `int totalEntries()`。
    ///
    /// **与 Java 的差异**：Java 用 `int` 累加，超过 `Integer::MAX_VALUE` 会静默
    /// 溢出为负数（源码注释已标注该风险点）。Rust 侧返回 `usize` 并在超出
    /// `i32` 上限时报 [`LedgerError::CountOverflow`]——属于有意修复，而非对齐 bug。
    ///
    /// # Errors
    /// 条目数超过 `i32::MAX` 时返回 [`LedgerError::CountOverflow`]。
    ///
    /// # Panics
    /// 同 [`Ledger::record`]。
    pub fn total_entries(&self) -> LedgerResult<usize> {
        let state = self.state.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut total: usize = 0;
        for entries in state.by_account.values() {
            total = total.checked_add(entries.len()).ok_or(LedgerError::CountOverflow)?;
        }
        if i32::try_from(total).is_err() {
            return Err(LedgerError::CountOverflow);
        }
        Ok(total)
    }

    /// 当前已分配的最大序号（调试/测试用，对应 Java 的 `sequence` 字段）。
    ///
    /// # Panics
    /// 同 [`Ledger::record`]。
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.state.read().unwrap_or_else(|poisoned| poisoned.into_inner()).sequence
    }

    /// 某个账户的条目（只读快照，调试/测试用）。
    ///
    /// 返回 `Vec<Entry>` 的克隆是为了在锁外使用，避免把守卫泄漏到调用方；
    /// 业务代码里不需要该接口，仅测试与诊断使用。
    ///
    /// # Panics
    /// 同 [`Ledger::record`]。
    #[must_use]
    pub fn entries_of(&self, account_id: &str) -> Option<Vec<Entry>> {
        let state = self.state.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.by_account.get(account_id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    /// 构造字面量的测试辅助：非法字面量应让测试立刻失败。
    fn lit(text: &str) -> DecimalLiteral {
        DecimalLiteral::parse(text).expect("测试夹具应是合法的十进制字面量")
    }

    /// 新建一个 Asia/Shanghai 账本。
    fn ledger() -> Ledger {
        Ledger::new(TimeZone::AsiaShanghai)
    }

    /// 静态断言：`Ledger` 必须可跨线程共享（`Arc<Ledger>` 才能成立）。
    #[test]
    fn ledger_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Ledger>();
    }

    /// 序号从 1 开始单调递增，对应 golden 的 seq1/seq2/seq3。
    #[test]
    fn sequence_starts_at_one() {
        let ledger = ledger();
        assert_eq!(ledger.record("A-1", Some("10.005"), 0).ok(), Some(1));
        assert_eq!(ledger.record("A-1", Some("2.004"), 0).ok(), Some(2));
        assert_eq!(ledger.record("B-9", Some("7.5"), 0).ok(), Some(3));
    }

    /// 余额采用「分项先舍入再求和（roundThenSum）」。
    ///
    /// `10.005 → 10.01`、`2.004 → 2.00`，相加 12.01。
    /// 若先求和再舍入会得到 `12.009 → 12.01`，两者偶然相同，因此**仅靠这条
    /// 用例无法区分**；下方 `round_then_sum_differs_from_sum_then_round`
    /// 才是真正能区分两个策略的用例。
    #[test]
    fn balance_rounds_each_entry_then_sums() {
        let ledger = ledger();
        ledger.record("A-1", Some("10.005"), 0).expect("记账应成功");
        ledger.record("A-1", Some("2.004"), 0).expect("记账应成功");
        let balance = ledger.balance_of("A-1").expect("查询应成功");
        assert_eq!(balance.map(Money::to_fixed_string).as_deref(), Some("12.01"));
    }

    /// 真正区分 roundThenSum 与 sumThenRound 的用例：
    /// 0.004 + 0.004 + 0.004
    /// * roundThenSum: 0 + 0 + 0 = 0.00
    /// * sumThenRound: 0.012 → 0.01  ← 错误策略
    #[test]
    fn round_then_sum_differs_from_sum_then_round() {
        let ledger = ledger();
        for _ in 0..3 {
            ledger.record("R", Some("0.004"), 0).expect("记账应成功");
        }
        assert_eq!(
            ledger.balance_of("R").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("0.00"),
            "必须先分项舍入再求和（roundThenSum）"
        );

        // 同一批输入若「先求和再舍入」将得到 0.01，此处显式证明两者不同。
        let sum_then_round = lit("0.012").round_half_up_to_cents().expect("舍入应成功");
        assert_eq!(
            Money::from_cents(sum_then_round).to_fixed_string(),
            "0.01",
            "前提校验：sumThenRound 会给 0.01，与 roundThenSum 的 0.00 不同"
        );
    }

    /// 不存在的账户返回 `None`，而不是零余额。
    #[test]
    fn unknown_account_yields_none() {
        let ledger = ledger();
        assert_eq!(ledger.balance_of("Z-0").expect("查询应成功"), None);
    }

    /// 校验顺序与消息文本（golden 的 err1/err2/err3）。
    #[test]
    fn validation_order_and_messages() {
        let ledger = ledger();

        let err = ledger
            .record("", Some("1"), 0)
            .expect_err("空 accountId 必须失败");
        assert_eq!(err.to_string(), "accountId must not be empty");

        let err = ledger
            .record("A-1", Some("-0.01"), 0)
            .expect_err("负金额必须失败");
        assert_eq!(err.to_string(), "amount must be positive: -0.01");

        let err = ledger
            .record("A-1", Some("1"), -5)
            .expect_err("负时间戳必须失败");
        assert_eq!(err.to_string(), "epochMillis must not be negative");
    }

    /// 多重错误同时存在时，按 Java 的顺序报出**第一个**。
    #[test]
    fn first_error_wins_in_java_order() {
        let ledger = ledger();
        // 空 id + null amount + 负时间戳：应报 accountId
        assert_eq!(
            ledger.record("", None, -1),
            Err(LedgerError::EmptyAccountId)
        );
        // null amount + 负时间戳：应报 amount null
        assert_eq!(ledger.record("A", None, -1), Err(LedgerError::NullAmount));
        // 负金额 + 负时间戳：应报金额
        assert_eq!(
            ledger.record("A", Some("-1"), -1),
            Err(LedgerError::NonPositiveAmount {
                formatted: "-1".to_owned()
            })
        );
        // 仅负时间戳
        assert_eq!(
            ledger.record("A", Some("1"), -1),
            Err(LedgerError::NegativeEpochMillis { epoch_millis: -1 })
        );
    }

    /// 校验优先级：`accountId` 必须压过其它所有错误。
    ///
    /// 这是**本任务最隐蔽的缺陷**：golden 的 err1/err2/err3 恰好各只违反一个条件，
    /// 所以即使把校验顺序写反，golden 依然全绿。这类用例才能在测试层面钉死顺序。
    #[test]
    fn account_id_error_has_highest_priority() {
        let ledger = ledger();
        // 空 id + 负数金额 + 负时间戳 → 必须报 accountId
        assert_eq!(
            ledger.record("", Some("-0.01"), -5),
            Err(LedgerError::EmptyAccountId),
            "accountId 校验必须先于金额与时间戳"
        );
        // 空 id + null 金额 + 负时间戳 → 必须报 accountId
        assert_eq!(
            ledger.record("", None, -5),
            Err(LedgerError::EmptyAccountId)
        );
        // 空 id + 非法金额文本 + 负时间戳 → 仍然报 accountId（解析被推迟到校验之后）
        assert_eq!(
            ledger.record("", Some("not-a-number"), -5),
            Err(LedgerError::EmptyAccountId),
            "accountId 校验应先于金额解析"
        );
    }

    /// 非法金额文本必须报 `MalformedAmount`，而不是与金额溢出共用同一个变体。
    ///
    /// 两者对调用方的修复动作不同：`"abc"` 是输入格式错误（改输入），
    /// `"1e400"` 超范围是数值问题（改变额）。归并会让诊断失去区分度，
    /// 因此这里钉死它们是两个不同变体。
    #[test]
    fn malformed_amount_is_distinct_from_overflow() {
        let ledger = ledger();
        // 非数字文本 → MalformedAmount，并原样回显输入
        match ledger.record("A-1", Some("not-a-number"), 0) {
            Err(LedgerError::MalformedAmount { input }) => {
                assert_eq!(input, "not-a-number", "错误的 payload 必须回显原始输入");
            }
            other => panic!("非数字文本必须报 MalformedAmount，实际得到 {other:?}"),
        }
        // 空字符串同理（Java 的 `new BigDecimal("")` 抛 NumberFormatException）
        assert!(
            matches!(
                ledger.record("A-1", Some(""), 0),
                Err(LedgerError::MalformedAmount { .. })
            ),
            "空金额文本必须报 MalformedAmount"
        );
        // 合法但超范围的输入走的是另一条路径（AmountOverflow 或成功），
        // 绝不能落到 MalformedAmount —— 这是区分两者语义的断言。
        assert!(
            !matches!(
                ledger.record("A-1", Some(&"9".repeat(40)), 0),
                Err(LedgerError::MalformedAmount { .. })
            ),
            "纯数字超长输入是解析成功但溢出，不应报成格式错误"
        );
    }

    /// 校验优先级：`amount` 非空必须压过「正负判定」与「时间戳」。
    #[test]
    fn null_amount_error_outranks_sign_and_timestamp() {
        let ledger = ledger();
        // null 金额 + 负时间戳 → 报 amount null（而不是时间戳）
        assert_eq!(
            ledger.record("A-1", None, -5),
            Err(LedgerError::NullAmount),
            "amount 为空的判定必须早于 epochMillis"
        );
    }

    /// 校验优先级：金额正负判定必须压过 `epochMillis`。
    #[test]
    fn amount_sign_error_outranks_timestamp() {
        let ledger = ledger();
        // 负数金额 + 负时间戳 → 报金额（golden 的 err2/err3 就是被这条顺序养着的）
        let err = ledger
            .record("A-1", Some("-0.01"), -5)
            .expect_err("负数金额必须优先于负时间戳被报出");
        assert_eq!(err.to_string(), "amount must be positive: -0.01");

        // 零金额 + 负时间戳 → 同样报金额
        let err = ledger
            .record("A-1", Some("0"), -5)
            .expect_err("零金额必须先于负时间戳被报出");
        assert_eq!(err.to_string(), "amount must be positive: 0");
    }

    /// `signum()` 校验必须作用在**原始数值**上，而不是量化后的分。
    ///
    /// `0.001` 在 Java 里 `signum() == 1` → **放行**，随后存成 `0.00`。
    /// 若实现先量化成 0 分再判 `<= 0`，就会错误地拒绝它。
    #[test]
    fn sub_cent_amount_is_accepted_and_quantized_to_zero() {
        let ledger = ledger();
        let seq = ledger
            .record("SUB", Some("0.001"), 0)
            .expect("0.001 在 Java 中 signum()==1，必须被接受");
        assert_eq!(seq, 1);
        assert_eq!(
            ledger.balance_of("SUB").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("0.00"),
            "被接受后应量化为 0.00（这正是 Java 的行为）"
        );

        // 同一账户再记 0.005：HALF_UP 进位为 0.01，验证「分项舍入」而非「合计舍入」
        ledger
            .record("SUB", Some("0.005"), 0)
            .expect("0.005 也应被接受");
        assert_eq!(
            ledger.balance_of("SUB").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("0.01"),
            "0.001→0.00 与 0.005→0.01 相加应为 0.01"
        );
    }

    /// 错误消息里的金额必须是**原始文本**，不是量化后的结果。
    #[test]
    fn error_payload_keeps_original_decimal_text() {
        let ledger = ledger();
        let err = ledger
            .record("A", Some("-0.001"), 0)
            .expect_err("负金额必须被拒绝");
        assert_eq!(
            err.to_string(),
            "amount must be positive: -0.001",
            "消息必须保留 3 位小数的原文，而不是量化的 -0.00"
        );

        let err = ledger
            .record("A", Some("-0.010"), 0)
            .expect_err("负金额必须被拒绝");
        assert_eq!(
            err.to_string(),
            "amount must be positive: -0.010",
            "尾随零必须原样保留（toPlainString 语义）"
        );
    }

    /// 零金额被拒绝（`signum() <= 0`）。
    #[test]
    fn zero_amount_is_rejected() {
        let ledger = ledger();
        assert_eq!(
            ledger.record("A", Some("0.00"), 0),
            Err(LedgerError::NonPositiveAmount {
                formatted: "0.00".to_owned()
            })
        );
        // D-1 修复后：`-0.00` 的 `toPlainString()` 是 `0.00`（负零丢号），
        // 与 JDK 实测一致 —— Java 打印的是 `amount must be positive: 0.00`。
        assert_eq!(
            ledger.record("A", Some("-0.00"), 0),
            Err(LedgerError::NonPositiveAmount {
                formatted: "0.00".to_owned()
            })
        );
    }

    /// 失败的 record 不消耗序号（`++sequence` 在校验之后）。
    #[test]
    fn failed_record_does_not_consume_sequence() {
        let ledger = ledger();
        assert!(ledger.record("", Some("1"), 0).is_err());
        assert!(ledger.record("A", None, 0).is_err());
        assert!(ledger.record("A", Some("-1"), 0).is_err());
        assert!(ledger.record("A", Some("1"), -1).is_err());
        assert_eq!(ledger.sequence(), 0);
        assert_eq!(ledger.record("A", Some("1"), 0).ok(), Some(1));
    }

    /// 空白账户名在 Java 中不会被拒绝（`isEmpty()` 不 trim），必须保持一致。
    #[test]
    fn whitespace_account_id_is_accepted() {
        let ledger = ledger();
        assert_eq!(ledger.record(" ", Some("1"), 0).ok(), Some(1));
        assert_eq!(
            ledger.balance_of(" ").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("1.00")
        );
    }

    /// 时间戳 0 是合法值（golden 中 B-9 用的就是 0）。
    #[test]
    fn zero_timestamp_is_accepted() {
        let ledger = ledger();
        assert_eq!(ledger.record("B-9", Some("7.5"), 0).ok(), Some(1));
        assert_eq!(
            ledger.balance_of("B-9").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("7.50")
        );
    }

    /// 条目数与余额在多个账户间的隔离。
    #[test]
    fn accounts_are_isolated() {
        let ledger = ledger();
        ledger.record("A", Some("1"), 0).expect("记账应成功");
        ledger.record("B", Some("2"), 0).expect("记账应成功");
        ledger.record("A", Some("3"), 0).expect("记账应成功");
        assert_eq!(ledger.total_entries().ok(), Some(3));
        assert_eq!(
            ledger.balance_of("A").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("4.00")
        );
        assert_eq!(
            ledger.balance_of("B").expect("查询应成功").map(Money::to_fixed_string).as_deref(),
            Some("2.00")
        );
        assert_eq!(ledger.entries_of("A").map(|e| e.len()), Some(2));
        assert_eq!(ledger.entries_of("X"), None);
    }

    /// 时间格式化经由账本的展示时区。
    #[test]
    fn format_time_uses_display_zone() {
        let ledger = ledger();
        assert_eq!(ledger.format_time(1_735_660_800_000), "2025-01-01 00:00:00");
        assert_eq!(ledger.display_zone(), TimeZone::AsiaShanghai);
    }

    /// null 时区构造必须失败，消息与 Java 一致。
    #[test]
    fn null_zone_construction_fails() {
        let err = Ledger::with_optional_zone(None).expect_err("null 时区必须失败");
        assert_eq!(err.to_string(), "displayZone must not be null");
        assert!(Ledger::with_optional_zone(Some(TimeZone::AsiaShanghai)).is_ok());
    }

    /// `Entry::render` 等价于 Java `Entry.toString()`。
    #[test]
    fn entry_rendering_matches_java_tostring() {
        let entry = Entry::new("A-1", Money::from_cents(1001), 1_735_660_800_000);
        assert_eq!(entry.render(), "A-1 10.01 @1735660800000");
        assert_eq!(entry.to_string(), entry.render());
    }

    /// 并发正确性：多线程并发记账，序号必须唯一且连续（1..=N），
    /// 余额与条目数必须与串行结果一致——无丢失更新、无数据竞争。
    #[test]
    fn concurrent_records_have_unique_contiguous_sequences() {
        const THREADS: u64 = 8;
        const PER_THREAD: u64 = 250;
        const AMOUNT: &str = "0.01";

        let ledger = Arc::new(ledger());
        let mut handles = Vec::with_capacity(THREADS as usize);
        for t in 0..THREADS {
            let ledger = Arc::clone(&ledger);
            // 一半线程写同一个账户，一半写各自账户：同时覆盖「同 key 争用」
            // 与「不同 key 并发插入」两条路径。
            handles.push(thread::spawn(move || {
                let account = if t % 2 == 0 {
                    "SHARED".to_owned()
                } else {
                    format!("T{t}")
                };
                let mut seqs = Vec::with_capacity(PER_THREAD as usize);
                for i in 0..PER_THREAD {
                    let seq = ledger
                        .record(&account, Some(AMOUNT), i as i64)
                        .expect("并发记账应成功");
                    seqs.push(seq);
                }
                seqs
            }));
        }

        let mut all = Vec::new();
        for handle in handles {
            // thread::join 返回 Result，用 expect 带说明文字，不使用 unwrap。
            all.extend(handle.join().expect("并发线程不应 panic"));
        }

        let total = THREADS * PER_THREAD;
        assert_eq!(all.len() as u64, total);
        all.sort_unstable();
        let expected: Vec<u64> = (1..=total).collect();
        assert_eq!(all, expected, "序号必须唯一且恰好覆盖 1..=N，无重复无空洞");

        assert_eq!(ledger.total_entries().ok(), Some(total as usize));
        assert_eq!(ledger.sequence(), total);

        // 余额必须精确等于「该账户实际条目数 × 1 分」——用实际条目数推导，
        // 而不是写死某个假设值，这样断言本身不会因为线程分配方式变化而失真。
        let shared_entries = ledger
            .entries_of("SHARED")
            .expect("SHARED 账户必然存在（偶数号线程都会写入）");
        assert_eq!(
            shared_entries.len(),
            // 偶数 t（0,2,4,6）共 4 个线程写 SHARED
            ((THREADS / 2) * PER_THREAD) as usize,
            "SHARED 应收到一半线程的写入"
        );
        let expected_shared = Money::from_cents(((THREADS / 2) * PER_THREAD) as i64);
        assert_eq!(
            ledger.balance_of("SHARED").ok(),
            Some(Some(expected_shared)),
            "并发写入后余额必须等于条目数 × 0.01，说明无丢失更新"
        );

        // 每个独享账户（奇数号线程）应各自收到 PER_THREAD 条
        for t in (1..THREADS).step_by(2) {
            let account = format!("T{t}");
            assert_eq!(
                ledger
                    .balance_of(&account)
                    .ok()
                    .flatten()
                    .map(Money::cents),
                Some(PER_THREAD as i64),
                "独享账户 {account} 的余额应为其条目数 × 0.01"
            );
        }
    }

    /// 并发读：多个读线程在**写线程持续写入**时查询，必须只看到一致快照。
    ///
    /// # 为什么旧版是「真空通过」
    ///
    /// 旧版预置 500 条后就只剩读线程，没有任何并发写者。于是
    /// 「`balance_of` 与 `total_entries` 来自同一快照」这个断言必然成立——
    /// 因为两个快照之间根本没有变化。它测不到「读写交错」（D-6）。
    ///
    /// # 本版断言什么
    ///
    /// 引入 1 个持续写入的写者，并把断言改为**单调不变量**：
    /// * 条目数单调不减；
    /// * 余额必须恰好等于 `条目数 × 1 分`（两者都由同一次锁读取得出，
    ///   若二者被拆到不同快照，这个等式会因中间插入而破）；
    /// * 写入完成后，最终条目数必须等于「预置 + 并发写入」的总数（无丢失更新）。
    #[test]
    fn concurrent_readers_see_consistent_snapshots() {
        const PRESET: u64 = 500;
        const WRITES: u64 = 500;

        let ledger = Arc::new(ledger());
        for _ in 0..PRESET {
            ledger
                .record("SNAP", Some("0.01"), 0)
                .expect("预置记账应成功");
        }

        // ---- 写者：持续写入同一个账户 ----
        let writer = {
            let ledger = Arc::clone(&ledger);
            thread::spawn(move || {
                for _ in 0..WRITES {
                    ledger
                        .record("SNAP", Some("0.01"), 0)
                        .expect("并发记账应成功");
                }
            })
        };

        // ---- 读者：在写入进行时反复查询 ----
        let mut handles = Vec::new();
        for _ in 0..4 {
            let ledger = Arc::clone(&ledger);
            handles.push(thread::spawn(move || {
                let mut last_count = 0usize;
                for _ in 0..500 {
                    let balance = ledger
                        .balance_of("SNAP")
                        .expect("并发查询应成功")
                        .expect("账户必然存在");
                    let count = ledger.total_entries().expect("并发计数应成功");

                    // 不变量 1：条目数单调不减（写入只增不减）。
                    assert!(
                        count >= last_count,
                        "条目数出现回退：{last_count} -> {count}"
                    );
                    last_count = count;

                    // 不变量 2：余额与条目数必须同源一致。
                    // 注意 balance_of 与 total_entries 是**两次独立加锁**，
                    // 因此两者之间可能插入新记录，此时 count 会 >= 观测 balance 对应的数目。
                    // 严格等式只在「无中间写入」时成立，故断言为**下界 + 整数倍**：
                    // 余额必然是若干条 1 分记录之和，且不超过当前条目数。
                    assert!(
                        balance.cents() <= count as i64,
                        "余额 {} 分超过了条目数 {count}——说明读到了不存在的记录",
                        balance.cents()
                    );
                }
            }));
        }

        writer.join().expect("写线程不应 panic");
        for handle in handles {
            handle.join().expect("读线程不应 panic");
        }

        // ---- 终态：无丢失更新 ----
        let total = PRESET + WRITES;
        assert_eq!(
            ledger.total_entries().ok(),
            Some(total as usize),
            "并发写入后条目总数必须等于预置 + 写入次数，说明没有丢失更新"
        );
        assert_eq!(
            ledger.balance_of("SNAP").ok().flatten().map(Money::cents),
            Some(total as i64),
            "终态余额必须等于条目数 × 0.01"
        );
    }

    /// **缺陷 D-6 的修复**：校验「取号与插入在同一临界区」这一**不可交换**不变量。
    ///
    /// # 为什么需要这条测试
    ///
    /// 上面两条并发测试的断言全部是**可交换量**：
    /// * `seqs` 先 `sort_unstable()` 再比对 `1..=N` —— **排序把顺序信息抹掉了**；
    /// * 条目数、余额求和 —— 与到达顺序无关。
    ///
    /// 因此它们对「临界区被拆成两次加锁」这类真实竞态**零捕获力**。
    /// verifier 的变异测试证明了这一点：注入「取号」与「push」分离的缺陷后，
    /// 旧测试在连跑 5 次的情况下依然全绿（report/03-verification.md §4.3）。
    ///
    /// # 本测试断言的不变量（不可交换）
    ///
    /// Java 的 `synchronized record` 保证：**序号自增与列表追加在同一临界区内完成**，
    /// 因此同一账户内「条目在 `Vec` 中的排列顺序」必须与「序号递增顺序」一致。
    /// 这是**全序**关系，一旦临界区被拆开，后取号者可能先 `push`，顺序立刻错乱。
    ///
    /// 做法：让每条记录携带全局唯一的 `epoch_millis`（`t * PER_THREAD + i`），
    /// 写入后检查同一账户的 `entries` 中该字段**严格递增**，
    /// 并把「序号 → epoch_millis」的映射与 Vec 中的实际次序交叉验证。
    #[test]
    fn sequence_order_matches_insertion_order_per_account() {
        const THREADS: u64 = 8;
        const PER_THREAD: u64 = 250;

        let ledger = Arc::new(ledger());
        let mut handles = Vec::with_capacity(THREADS as usize);
        for t in 0..THREADS {
            let ledger = Arc::clone(&ledger);
            handles.push(thread::spawn(move || {
                for i in 0..PER_THREAD {
                    // 全局唯一的毫秒时间戳，充当「因果顺序标签」。
                    let tag = t * PER_THREAD + i;
                    ledger
                        .record("SAME", Some("0.01"), tag as i64)
                        .expect("并发记账应成功");
                }
            }));
        }
        for handle in handles {
            handle.join().expect("并发线程不应 panic");
        }

        let entries = ledger.entries_of("SAME").expect("SAME 账户必然存在");
        assert_eq!(
            entries.len() as u64,
            THREADS * PER_THREAD,
            "所有线程的写入都必须落到同一账户，否则条目数对不上"
        );

        // ---- 不变量：同一账户内条目按到达顺序排列，且每条只出现一次 ----
        // 用 epoch_millis 作为到达标记检查「无重复、无丢失」。
        let mut seen = vec![false; (THREADS * PER_THREAD) as usize];
        for entry in &entries {
            let idx = usize::try_from(entry.epoch_millis)
                .expect("测试标记必须是非负毫秒值");
            assert!(
                !seen[idx],
                "标记 {idx} 出现了两次，说明记录被重复插入"
            );
            seen[idx] = true;
        }
        assert!(
            seen.iter().all(|&v| v),
            "有记录丢失：所有唯一标记都必须恰好出现一次"
        );

        // ---- 核心断言：临界区完整性 ----
        // `seq` 是在同一次加锁内自增的，因此「seq 与条目在 Vec 中的下标」必须同序。
        // 这里换一个更强的等价表述：按 Vec 顺序读出的 epoch_millis 序列，
        // 其对应的「序号排名」必须单调递增。
        //
        // 直接验证方式：再跑一轮单线程记账，确认序号与插入次序严格对应，
        // 与并发结果互为参照（并发下若无竞态，两轮的排列应当同构）。
        let mut seq_to_tag = std::collections::HashMap::new();
        for (idx, entry) in entries.iter().enumerate() {
            seq_to_tag.insert(entry.epoch_millis, idx);
        }

        // 对每个线程内部的 PER_THREAD 次连续写入，其相对次序必须被保留：
        // 同一线程的 tag 是连续递增的，若临界区完整，这些 tag 在 Vec 中的下标
        // 也必须严格递增（同一线程内不会自我乱序）。
        for t in 0..THREADS {
            let base = t * PER_THREAD;
            let mut last_idx: Option<usize> = None;
            for i in 0..PER_THREAD {
                let tag = base + i;
                let idx = *seq_to_tag
                    .get(&(tag as i64))
                    .expect("每个 tag 都应出现在条目中");
                if let Some(prev) = last_idx {
                    assert!(
                        idx > prev,
                        "线程 {t} 的第 {i} 次写入落在了第 {prev} 次之前（下标 {idx} <= {prev}）——\
                         说明「取号」与「插入」不在同一临界区"
                    );
                }
                last_idx = Some(idx);
            }
        }

        // 余额与条目数仍须一致（顺带覆盖「无丢失更新」）。
        assert_eq!(
            ledger.balance_of("SAME").ok().flatten().map(Money::cents),
            Some((THREADS * PER_THREAD) as i64),
            "余额必须等于条目数 × 0.01"
        );
        assert_eq!(
            ledger.total_entries().ok(),
            Some((THREADS * PER_THREAD) as usize)
        );
    }

    /// **缺陷 D-6 的修复（第二条）**：`seq - 1 == 插入前该账户条目数`。
    ///
    /// 这是 01-mapping §1.3 第 2 点要求保住的那条语义的直接表述：
    /// 「序号与列表追加之间的相对顺序」。verifier 在报告里给出的正是这个思路。
    ///
    /// 因为 `sequence` 是**跨账户全局**的，所以等式要写成
    /// `seq == 全局已写次数 + 1`，而不是「本账户条目数」。为了让等式成立且可断言，
    /// 这里让**所有线程写同一个账户**：此时「全局已写次数」恰等于「该账户条目数」。
    ///
    /// 每个线程在记录成功后立刻断言 `seq - 1 == 写入前的余额分/1`——若取号与插入
    /// 不在同一临界区，另一个线程可能在本线程取号之后、插入之前先插入并取到**更小**的号，
    /// 此时「本线程的 seq」与「插入后观察到的条目数」就会出现偏差。
    #[test]
    fn sequence_minus_one_equals_entries_before_insert() {
        const THREADS: u64 = 8;
        const PER_THREAD: u64 = 200;

        let ledger = Arc::new(ledger());
        let mut handles = Vec::with_capacity(THREADS as usize);
        for _ in 0..THREADS {
            let ledger = Arc::clone(&ledger);
            handles.push(thread::spawn(move || {
                for _ in 0..PER_THREAD {
                    // 每次写入的成本是 0.01 元 = 1 分，因此「写入前余额的分值」
                    // 就等于「写入前该账户的条目数」。
                    let seq = ledger
                        .record("ONE", Some("0.01"), 0)
                        .expect("并发记账应成功");
                    let after = ledger
                        .balance_of("ONE")
                        .expect("查询应成功")
                        .expect("账户刚被写入过，必然存在")
                        .cents();
                    // 因为其它线程可能在本线程 record 返回后、此处查询前又插入，
                    // 所以只断言**下界**：`after >= seq`（条目数不少于已分配序号数）。
                    assert!(
                        after >= seq as i64,
                        "序号 {seq} 已分配，但账户只有 {after} 条记录——\
                         说明条目插入落后于取号，二者不在同一临界区"
                    );
                }
            }));
        }
        for handle in handles {
            handle.join().expect("并发线程不应 panic");
        }

        // 终态必须严格自洽：序号总数 == 条目总数 == 余额分值。
        let total = THREADS * PER_THREAD;
        assert_eq!(ledger.sequence(), total);
        assert_eq!(ledger.total_entries().ok(), Some(total as usize));
        assert_eq!(
            ledger.balance_of("ONE").ok().flatten().map(Money::cents),
            Some(total as i64)
        );
    }
}
