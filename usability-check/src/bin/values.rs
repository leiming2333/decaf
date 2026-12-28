//! 关键检验：被「接受」的输入，**存储的数值**是否与 Java 一致。
//!
//! 接受/拒绝的判定一致还不够 —— 若接受后解析成了错的值，
//! 那是静默的数据损坏，比直接报错危险得多。

use account_ledger::{Ledger, TimeZone};

fn main() {
    let ledger = Ledger::new(TimeZone::AsiaShanghai);

    // (输入, Java 的 setScale(2, HALF_UP) 结果)
    let expected = [
        ("10", "10.00"),
        ("10.5", "10.50"),
        ("10.500", "10.50"),
        (".5", "0.50"),
        ("5.", "5.00"),
        ("+5.00", "5.00"),
        ("00.50", "0.50"),
        ("0.001", "0.00"),
        ("0.005", "0.01"),
        ("1e3", "1000.00"),
        ("1E3", "1000.00"),
        ("12.345", "12.35"),
        ("1.005", "1.01"),
        ("2.675", "2.68"),
    ];

    println!("{:<10} {:<10} {:<10} {}", "输入", "Rust", "Java", "判定");
    println!("{}", "-".repeat(46));

    let mut bad = 0usize;
    for (i, (input, want)) in expected.iter().enumerate() {
        let id = format!("V-{i}");
        let got = match ledger.record(&id, Some(input), 0) {
            Ok(_) => ledger
                .balance_of(&id)
                .ok()
                .flatten()
                .map_or("<无>".to_owned(), |m| m.to_fixed_string()),
            Err(e) => format!("<拒绝:{e}>"),
        };
        let ok = got == *want;
        if !ok {
            bad += 1;
        }
        println!(
            "{:<10} {:<10} {:<10} {}",
            format!("{input}"),
            got,
            want,
            if ok { "✓" } else { "✗ 不一致" }
        );
    }

    println!("\n不一致数量 = {bad}");
    if bad > 0 {
        println!("⚠ 存在静默数值错误");
    } else {
        println!("✓ 全部输入的存储值与 Java 完全一致");
    }
}
