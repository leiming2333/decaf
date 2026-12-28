//! 真实用户最容易踩到的输入边界。
//!
//! 目的不是复验内部逻辑，而是回答：**别人照着文档用，会不会被意外行为咬到？**

use account_ledger::{Ledger, TimeZone};

fn main() {
    let ledger = Ledger::new(TimeZone::AsiaShanghai);

    println!("=== 金额输入的各种写法 ===");
    for input in [
        "10",
        "10.5",
        "10.500",
        ".5",
        "5.",
        "+5.00",
        "00.50",
        "-00.50",
        "0.001",
        "0.005",
        "  10.00  ",
        "1e3",
        "1,000.00",
        "",
        "abc",
    ] {
        let outcome = match ledger.record("EDGE", Some(input), 0) {
            Ok(seq) => format!("接受 seq={seq}"),
            Err(e) => format!("拒绝 → {e}"),
        };
        println!("  {input:>12?} → {outcome}");
    }

    println!("\n=== 合法 id 的边界 ===");
    for id in ["A-1", " ", "  ", "A 1", "账户-1", "a", &"x".repeat(200)] {
        let shown = if id.len() > 12 {
            format!("{}…(len={})", &id[..6], id.len())
        } else {
            id.to_owned()
        };
        let outcome = match ledger.record(id, Some("1.00"), 0) {
            Ok(_) => "接受".to_owned(),
            Err(e) => format!("拒绝 → {e}"),
        };
        println!("  {shown:>16} → {outcome}");
    }

    println!("\n=== 时间戳边界 ===");
    for ms in [0i64, 1, -1, i64::MAX, i64::MIN] {
        println!("  {ms:>20} → format_time = {:?}", ledger.format_time(ms));
    }

    println!("\n=== 历史的已知差异（文档已声明）===");
    // 1988-05-01 09:00 Asia/Shanghai 在 Java 里是 +09:00（中国当年有夏令时）
    println!("  1988 年 578448000000 → {}", ledger.format_time(578_448_000_000));
    println!("  （Java 版此处为 1988-05-01 09:00:00 —— 固定 +8 会差 1 小时）");

    println!("\n=== 大额金额（定点范围）===");
    for input in ["92233720368547758.07", "92233720368547758.08", "1".repeat(30).as_str()] {
        let shown = if input.len() > 24 {
            format!("{}…(len={})", &input[..10], input.len())
        } else {
            input.to_owned()
        };
        let outcome = match ledger.record("BIG", Some(input), 0) {
            Ok(seq) => format!("接受 seq={seq}"),
            Err(e) => format!("拒绝 → {e}"),
        };
        println!("  {shown:>28} → {outcome}");
    }
}
