//! 端到端 golden 测试：直接运行编译出的**二进制**，逐字节比对 stdout。
//!
//! 为什么要有这一层：`src/main.rs` 里的单元测试断言的是「语义产物」，
//! 而本测试断言的是**真正进程的 stdout 字节流**——它能捕获 `println!`
//! 被改成 `print!`、多出空行、换行符被替换成 CRLF 之类的问题。
//!
//! 这里用 `env!("CARGO_BIN_EXE_account-ledger")` 取得 cargo 已经构建好的
//! 二进制路径（Cargo 提供的编译期环境变量，不需要手工拼 `target/debug/...`）。

// 集成测试是**独立 crate 根**，`src/lib.rs` 里的 `#![cfg_attr(test, allow(...))]`
// 对它不生效（该文件在 clippy 眼里是 test target，但 crate 内部没有 `cfg(test)`）。
// 提示词允许测试使用带说明的 `expect("...")`，故在此单独豁免 `expect_used`。
// 注意：这里**只**豁免 `expect_used`，`unwrap_used` 仍然生效。
#![allow(clippy::expect_used)]

use std::process::Command;

/// golden 基准：来自 Java 程序真实运行输出，必须逐字节一致。
const GOLDEN: &str = "\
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
";

/// 运行二进制并返回 (stdout, stderr, 退出码是否成功)。
fn run_binary() -> (String, String, bool) {
    let exe = env!("CARGO_BIN_EXE_account-ledger");
    let output = Command::new(exe)
        .output()
        .expect("应能启动 account-ledger 二进制（cargo test 会先构建它）");
    let stdout = String::from_utf8(output.stdout).expect("stdout 应是合法 UTF-8");
    let stderr = String::from_utf8(output.stderr).expect("stderr 应是合法 UTF-8");
    (stdout, stderr, output.status.success())
}

/// 整段 stdout 必须与 golden 完全相等（含结尾换行）。
#[test]
fn stdout_matches_golden_byte_for_byte() {
    let (stdout, stderr, ok) = run_binary();
    assert!(ok, "二进制应以退出码 0 结束；stderr={stderr}");
    assert_eq!(stdout, GOLDEN, "stdout 与 golden 不一致");
}

/// 行数必须是 11 行，防止多/少一行却被「恰好前缀相同」漏判。
#[test]
fn stdout_has_exactly_eleven_lines() {
    let (stdout, _stderr, _ok) = run_binary();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 11, "golden 应为 11 行，实际 {}", lines.len());
}

/// 逐行比对，失败时能直接看出是第几行、期望什么、实际什么。
#[test]
fn stdout_line_by_line_report() {
    let (stdout, _stderr, _ok) = run_binary();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    let actual: Vec<&str> = stdout.lines().collect();
    for (idx, (want, got)) in expected.iter().zip(actual.iter()).enumerate() {
        assert_eq!(want, got, "第 {} 行不一致", idx + 1);
    }
    assert_eq!(expected.len(), actual.len(), "行数不一致");
}

/// 必须使用 LF（不能是 CRLF）——Java `println` 与 Rust `println!` 都只写 `\n`。
#[test]
fn newlines_are_lf_only() {
    let (stdout, _stderr, _ok) = run_binary();
    assert!(
        !stdout.contains('\r'),
        "stdout 不应包含 CR；实际字节中存在 \\r"
    );
    assert!(stdout.ends_with('\n'), "stdout 应以单个 \\n 结尾");
    assert!(!stdout.ends_with("\n\n"), "stdout 不应有尾部空行");
}

/// 关键语义点单独抽取断言，便于定位回归来源。
#[test]
fn critical_lines_have_expected_values() {
    let (stdout, _stderr, _ok) = run_binary();
    // 分项舍入：10.005→10.01，2.004→2.00，合计 12.01
    assert!(stdout.contains("balanceA=12.01\n"), "balanceA 应为 12.01");
    // 7.5 必须补零成 7.50
    assert!(stdout.contains("balanceB=7.50\n"), "balanceB 必须补零为 7.50");
    // 不存在的账户必须给 <none>，而不是 0.00
    assert!(
        stdout.contains("balanceZ=<none>\n"),
        "balanceZ 必须是 <none>，不能用 0 哨兵值"
    );
    // 时区：UTC+8 固定偏移
    assert!(
        stdout.contains("time=2025-01-01 00:00:00\n"),
        "time 行应为 2025-01-01 00:00:00"
    );
}
