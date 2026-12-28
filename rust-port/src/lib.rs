//! `account-ledger`：Java `AccountLedger` 的 Rust 等价实现（零第三方依赖）。
//!
//! # 模块划分
//!
//! | 模块 | 职责 | 对应 Java |
//! | --- | --- | --- |
//! | [`error`] | 具体错误枚举 + `Display` / `std::error::Error` | `IllegalArgumentException` |
//! | [`money`] | 十进制字面量、HALF_UP 舍入、`i64` 分定点金额 | `BigDecimal` + `RoundingMode.HALF_UP` |
//! | [`datetime`] | 固定 `UTC+8` 时区与 `yyyy-MM-dd HH:mm:ss` 渲染 | `ZoneId` + `DateTimeFormatter` |
//! | [`ledger`] | 账本核心逻辑与并发控制 | `AccountLedger` 类 |
//!
//! # 快速上手
//!
//! ```
//! use account_ledger::{Ledger, TimeZone};
//!
//! # fn main() -> Result<(), account_ledger::LedgerError> {
//! let ledger = Ledger::new(TimeZone::AsiaShanghai);
//! let seq = ledger.record("A-1", Some("10.005"), 1_735_660_800_000)?;
//! assert_eq!(seq, 1);
//! // 10.005 按 HALF_UP 舍入到 10.01
//! assert_eq!(ledger.balance_of("A-1")?.map(|m| m.to_fixed_string()).as_deref(), Some("10.01"));
//! # Ok(())
//! # }
//! ```
//!
//! # 金额为什么以字符串入参
//!
//! [`Ledger::record`] 的金额参数是 `&str` 而非 [`Money`]。这样 `signum()`
//! 校验能作用于**原始数值**：`0.001` 被判为正而**放行**、随后量化为 `0.00`，
//! 与 Java 完全一致；若先量化再判正负，`0.001` 会被错误拒绝。
//! 同时 `NonPositiveAmount` 能携带原始文本（`-0.01` 而非 `0.00`）。
//! 详见 [`ledger::Ledger::record`] 的文档。
//!
//! # 全局不变量
//!
//! 1. **无浮点**：本 crate 不包含任何 `f32`/`f64` 算术，金额全程是 `i64` 分。
//! 2. **业务代码零 `unwrap()`、零 `expect()`**：一律用 `?` / `Result`。
//!    测试代码零 `unwrap()`，允许**带说明**的 `expect("...")`。
//! 3. **无 `unsafe`**：`Cargo.toml` 的 `[lints.rust] unsafe_code = "forbid"` 强制。
//! 4. **可并发**：`Ledger` 为 `Send + Sync`，共享方式为 `Arc<Ledger>`。
//!
//! 编译期由 `[lints.clippy]` 与 `#![forbid(unsafe_code)]` 把关：
//! `unwrap_used` 与 `expect_used` 均为 `"warn"`，`cargo clippy --all-targets -- -D warnings`
//! 会将其升级为错误。测试侧的 `expect` 通过 `cfg_attr(test, allow(...))` 精确豁免。

#![deny(missing_docs)]
#![forbid(unsafe_code)]
// 业务代码零 `unwrap()` / 零 `expect()`：`Cargo.toml` 的 `[lints.clippy]` 把两条都设为
// `warn`，配合 CI 的 `-D warnings` 即为错误。但 `cargo clippy --all-targets` 会连
// `#[cfg(test)]` 一起检查，而提示词明确允许测试使用带说明的 `expect("...")`。
// 因此在**测试编译**时局部豁免 `expect_used`：生产编译（`not(test)`）仍然严格。
// 这保证了「业务代码拦、测试放行」两件事同时成立。
// 集成测试是独立 crate 根，`cfg(test)` 在其中不成立，故另在 tests/golden.rs 首行豁免。
#![cfg_attr(test, allow(clippy::expect_used))]
// 未来防护：本 crate 目前没有 `panic!`/`unreachable!`，也没有直接索引切片。
// 但这两类写法一旦被引入，会把「用 `Result` 表达失败」的契约悄悄破坏成运行时崩溃，
// 而普通 clippy 默认不会拦截。此处显式开启，让它们在写下的那一刻就编译失败。
// 测试中允许 `panic!`（断言失败的消息载体），故豁免测试编译。
#![cfg_attr(not(test), deny(clippy::panic))]
#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

pub mod datetime;
pub mod error;
pub mod ledger;
pub mod money;

pub use datetime::TimeZone;
pub use error::{LedgerError, LedgerResult};
pub use ledger::{Entry, Ledger};
pub use money::{DecimalLiteral, Money};

/// Java 演示程序使用的展示时区 `Asia/Shanghai` 的便捷常量。
pub const DEFAULT_ZONE: TimeZone = TimeZone::AsiaShanghai;
