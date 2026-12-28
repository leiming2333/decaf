//! 「这个库能不能被别的项目用」的真实检验。
//!
//! 这里刻意按**使用者视角**写，而不是按作者的测试视角：
//! 不假设内部结构，只依赖 `pub` API，走完整的 `?` 错误传播与 `Arc` 并发共享。

use std::sync::Arc;
use std::thread;

use account_ledger::{Ledger, LedgerError, TimeZone};

fn main() -> Result<(), LedgerError> {
    // ---- 场景 1：最基本的记账与查询 ----
    let ledger = Ledger::new(TimeZone::AsiaShanghai);
    let seq = ledger.record("A-1", Some("10.005"), 1_735_660_800_000)?;
    println!("[1] seq={seq}  余额={}", balance_text(&ledger, "A-1")?);

    // ---- 场景 2：HALF_UP 是否真的按 Java 口径量化 ----
    ledger.record("A-1", Some("2.004"), 1_735_664_400_000)?;
    println!("[2] A-1 累计={} (期望 12.01)", balance_text(&ledger, "A-1")?);

    // ---- 场景 3：账户不存在 vs 零金额，必须能区分 ----
    println!("[3] 不存在的账户 = {:?}", ledger.balance_of("Z-0")?);

    // ---- 场景 4：错误必须能被 match 出来，而不是只能打印 ----
    match ledger.record("", Some("1"), 0) {
        Err(LedgerError::EmptyAccountId) => println!("[4] 空 id 被拒绝 ✓"),
        other => println!("[4] 意外结果: {other:?}"),
    }
    match ledger.record("A-1", Some("abc"), 0) {
        Err(LedgerError::MalformedAmount { input }) => {
            println!("[4] 非法金额被拒绝 ✓ 回显={input:?}");
        }
        other => println!("[4] 意外结果: {other:?}"),
    }
    match ledger.record("A-1", Some("-5"), 0) {
        Err(e) => println!("[4] 负数被拒绝 ✓ 消息={e}"),
        other => println!("[4] 意外结果: {other:?}"),
    }

    // ---- 场景 5：时间格式化（真实业务都要展示时间）----
    println!("[5] 格式化 = {}", ledger.format_time(1_735_660_800_000));

    // ---- 场景 6：能否跨线程共享？这是“生产级”的硬指标 ----
    let shared = Arc::new(Ledger::new(TimeZone::AsiaShanghai));
    let mut handles = Vec::new();
    for t in 0..4 {
        let l = Arc::clone(&shared);
        handles.push(thread::spawn(move || {
            for i in 0..50 {
                let id = format!("T-{t}");
                l.record(&id, Some("0.01"), i)?;
            }
            Ok::<(), LedgerError>(())
        }));
    }
    for h in handles {
        // join 的外层是「线程是否 panic」，内层才是业务 `Result`；两层都要处理，
        // 否则内层错误会被静默丢弃（Rust 的 must_use 会就此给出警告）。
        h.join().expect("线程不应 panic")?;
    }
    println!(
        "[6] 4 线程 × 50 条 = 总条目 {} (期望 200)，T-0 余额={} (期望 0.50)",
        shared.total_entries()?,
        balance_text(&shared, "T-0")?
    );

    // ---- 场景 7：序列号唯一性（并发下最容易出错的地方）----
    let s1 = Arc::new(Ledger::new(TimeZone::AsiaShanghai));
    let mut hs = Vec::new();
    for _ in 0..8 {
        let l = Arc::clone(&s1);
        hs.push(thread::spawn(move || {
            let mut v = Vec::new();
            for i in 0..100 {
                if let Ok(s) = l.record("X", Some("0.01"), i) {
                    v.push(s);
                }
            }
            v
        }));
    }
    let mut all = Vec::new();
    for h in hs {
        all.extend(h.join().expect("线程不应 panic"));
    }
    all.sort_unstable();
    let unique = all.windows(2).all(|w| w[0] != w[1]);
    let contiguous = all.first() == Some(&1) && all.last() == Some(&800);
    println!(
        "[7] 800 个序号：无重复={unique} 覆盖 1..=800={contiguous} 实际首尾={:?}/{:?}",
        all.first(),
        all.last()
    );

    println!("\n全部场景跑完，无 panic。");
    Ok(())
}

/// 取余额并转成字符串；`None` 用 `<none>` 表示，与 Java 的 `Optional.empty()` 对齐。
fn balance_text(ledger: &Ledger, id: &str) -> Result<String, LedgerError> {
    Ok(ledger
        .balance_of(id)?
        .map_or_else(|| "<none>".to_owned(), |m| m.to_fixed_string()))
}
