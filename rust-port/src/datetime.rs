//! 时间与时区模块：零依赖实现 UTC+8 固定偏移的 `yyyy-MM-dd HH:mm:ss` 渲染。
//!
//! # 为什么不用 chrono
//!
//! 目标环境 crates.io 不可达（`index.crates.io` / `static.crates.io` 的 HTTPS
//! 均连接失败），且提示词要求「优先零第三方依赖」。因此本模块自行实现。
//!
//! # 限制说明（重要）
//!
//! 本模块只支持 **固定偏移** 时区，当前仅内置 `Asia/Shanghai = UTC+8`。
//!
//! ## 等价性边界：本模块只保证 **`epoch_millis >= CONTRACT_SAFE_FROM_MILLIS`
//! （即 `1992-01-01T00:00:00Z`）之后**与 Java 一致
//!
//! 此前版本的注释曾写「自 1991 年起不再使用夏令时」，这是**不准确的**。
//! 依据 JDK 25 内置 tzdb 实测（`verify-tmp/java/TzBoundary.java`），中国夏令时的
//! 真实区间是 **1986–1991 共六年**，其中 1991 年仍有 DST：
//!
//! | 年份 | 夏令时区间（实测） | 偏移 |
//! | --- | --- | --- |
//! | 1986 | 05-04 至 09-14 | `+09:00` |
//! | 1987 | 04-12 至 09-13 | `+09:00` |
//! | 1988 | 04-17 至 09-11 | `+09:00` |
//! | 1989 | 04-16 至 09-17 | `+09:00` |
//! | 1990 | 04-15 至 09-16 | `+09:00` |
//! | 1991 | 04-14 至 09-15 | `+09:00` |
//! | 1992 起 | 无 DST | `+08:00` |
//!
//! 实测复现（`epoch_millis = 578_448_000_000`）：
//! Java `1988-05-01 09:00:00 [+09:00]` vs 本模块 `1988-05-01 08:00:00`，**差 1 小时**。
//!
//! 此外，1901 年以前 IANA 记为地方平均时 `+08:05:43`（实测 `-3_153_600_000_000`
//! → Java `1870-01-25 08:05:43`），本模块同样无法复现。
//!
//! ## 为什么接受这个限制
//!
//! 1. 本程序的 golden 只涉及 2025 年与 `epochMillis = 0`，全部落在安全区内；
//! 2. 零依赖是硬约束（crates.io 不可达），复刻完整中国 DST 规则表需要精确到日的
//!    tzdata 数据，凭记忆硬编码历史日期比「诚实收窄契约」更容易引入静默错误；
//! 3. 契约已用测试钉死（`historical_dst_outside_contract_zone`），未来若要修复，
//!    该测试会立刻变成红灯，不会出现「已知缺陷但无护栏」。
//!
//! 若将来需要 1991 年之前的历史时区或其它时区，必须换用带 tzdata 的库
//! （如 `chrono` + `chrono-tz`），届时本模块的 [`TimeZone`] 需扩展为枚举或 trait。
//!
//! # 与 Java 的对应关系
//!
//! | Java | 本模块 |
//! | --- | --- |
//! | `ZoneId.of("Asia/Shanghai")` | [`TimeZone::AsiaShanghai`] |
//! | `Instant.ofEpochMilli(ms).atZone(z)` | [`TimeZone::to_local_secs`] |
//! | `DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss")` | [`TimeZone::format_time`] |
//! | 构造时 `displayZone == null` 抛异常 | 调用方传 `None` → [`LedgerError::NullDisplayZone`] |

use crate::error::LedgerError;

/// `format_time` 与 Java 逐字一致的**下界**（含）：`1992-01-01T00:00:00Z`。
///
/// 取值依据：JDK 实测显示中国夏令时止于 **1991-09-15**（1991 年 4 月 14 日至
/// 9 月 15 日仍为 `+09:00`），1992 年起全年恒为 `+08:00`。故取 1992-01-01
/// 作为「安全区」起点，留出充分的边界余量。
///
/// 见模块级文档「等价性边界」一节的实测表格。
pub const CONTRACT_SAFE_FROM_MILLIS: i64 = 694_224_000_000;

/// 演示/展示用固定偏移时区。
///
/// 对应 Java 构造器参数 `ZoneId displayZone`。Java 侧是「可传任意 ZoneId」，
/// Rust 侧收窄为一组已知的固定偏移（见模块注释中的限制说明）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeZone {
    /// `Asia/Shanghai`：UTC+8，无夏令时。
    AsiaShanghai,
}

impl TimeZone {
    /// 该时区相对 UTC 的固定偏移（秒）。
    #[must_use]
    pub const fn offset_seconds(self) -> i64 {
        match self {
            // UTC+8 = 8 * 3600。
            // 仅对 `epoch_millis >= CONTRACT_SAFE_FROM_MILLIS` 成立：
            // 1991-12 之前的六年里中国实行过夏令时（+09:00），见模块注释。
            Self::AsiaShanghai => 8 * 3600,
        }
    }

    /// 解析时区 ID（如 `"Asia/Shanghai"`）。
    ///
    /// 对应 `ZoneId.of(id)`：未知 ID 返回 `None`，由调用方映射为错误
    /// （Java 侧抛 `ZoneIdRules` 相关的异常，本工程统一走 [`LedgerError`]）。
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "Asia/Shanghai" => Some(Self::AsiaShanghai),
            _ => None,
        }
    }

    /// 把 epoch 毫秒转成本地时区的秒数。
    ///
    /// 对应 `Instant.ofEpochMilli(ms).atZone(zone)`。
    ///
    /// 使用 `div_euclid` 而不是 `/`：Rust 的整数除法向零取整，
    /// 而时间戳拆分要求**向下取整**（`-1 ms` 属于第 `-1` 秒的最后 1 毫秒）。
    /// 这与 Java `Instant.atZone` 的行为一致。
    #[must_use]
    pub fn to_local_secs(self, epoch_millis: i64) -> i64 {
        let secs = epoch_millis.div_euclid(1_000);
        secs.saturating_add(self.offset_seconds())
    }

    /// 渲染成 `yyyy-MM-dd HH:mm:ss`。
    ///
    /// 对应 `zdt.format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss"))`。
    /// 该 pattern 的 `yyyy` 是「公元纪年（proleptic year）」，与这里使用的
    /// 公历前推算法一致；`MM`/`dd`/`HH`/`mm`/`ss` 均为补零的两位十进制。
    ///
    /// 负时间戳（1970 年之前）也能正确渲染，因为算法以 1970-01-01 为原点
    /// 做整数日历推算，不依赖平台时间函数，也不会查 tzdata。
    ///
    /// # 等价性契约
    ///
    /// 与 Java 逐字一致的保证**仅覆盖** `epoch_millis >= CONTRACT_SAFE_FROM_MILLIS`
    /// （`1992-01-01T00:00:00Z` 起）。更早的时间戳会被渲染成 `UTC+8` 的结果，
    /// 而 Java 会按历史 DST 规则给出 `+09:00`——这是**已知差异**，
    /// 见模块级文档的等价性边界说明。
    #[must_use]
    pub fn format_time(self, epoch_millis: i64) -> String {
        let local = self.to_local_secs(epoch_millis);
        let (year, month, day, hour, minute, second) = civil_from_secs(local);
        let mut out = String::with_capacity(19);
        // 年份可能为负或超过 4 位（如 10000 年），`push_padded_i64` 处理正负号。
        push_padded_i64(&mut out, year, 4);
        out.push('-');
        push_padded_u32(&mut out, month, 2);
        out.push('-');
        push_padded_u32(&mut out, day, 2);
        out.push(' ');
        push_padded_u32(&mut out, hour, 2);
        out.push(':');
        push_padded_u32(&mut out, minute, 2);
        out.push(':');
        push_padded_u32(&mut out, second, 2);
        out
    }
}

/// 把有符号数写入 `out`，左侧补零到 `width` 位；负数先写 `-`。
///
/// 注意 `width` 只约束数字部分，符号位额外占用——这与
/// `DateTimeFormatter` 的 `yyyy` 对负数年份的处理一致（如 `-0044`）。
fn push_padded_i64(out: &mut String, value: i64, width: usize) {
    let negative = value < 0;
    if negative {
        out.push('-');
    }
    let digits = value.unsigned_abs().to_string();
    for _ in digits.len()..width {
        out.push('0');
    }
    out.push_str(&digits);
}

/// 把无符号数写入 `out`，左侧补零到 `width` 位。
fn push_padded_u32(out: &mut String, value: u32, width: usize) {
    let digits = value.to_string();
    for _ in digits.len()..width {
        out.push('0');
    }
    out.push_str(&digits);
}

/// 把「自 1970-01-01T00:00:00 起的秒数」分解为公历年月日时分秒。
///
/// 采用 Howard Hinnant 的 `civil_from_days` 算法（公历前推、常量时间、
/// 对负天数也正确），无任何除法余数符号问题以外的分支依赖。
/// 返回 `(year, month, day, hour, minute, second)`。
#[must_use]
pub fn civil_from_secs(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);

    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // 以 1970-01-01 为原点，先把纪元平移到 0000-03-01，使闰日落在年末，
    // 从而让「每 400 年 146097 天」的周期对齐。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]，0 表示三月
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if m <= 2 { y + 1 } else { y };

    (
        year,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
        u32::try_from(hour).unwrap_or(0),
        u32::try_from(minute).unwrap_or(0),
        u32::try_from(second).unwrap_or(0),
    )
}

/// 校验「可展示」的时区参数。
///
/// 对应 Java 构造器里的 `if (displayZone == null) throw ...`。
/// Rust 用 `Option<TimeZone>` 表达 null，因此 `None` 映射为
/// [`LedgerError::NullDisplayZone`]。
pub fn require_display_zone(zone: Option<TimeZone>) -> Result<TimeZone, LedgerError> {
    zone.ok_or(LedgerError::NullDisplayZone)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// golden 中的 `time=` 行：1735660800000 ms → 2025-01-01 00:00:00 (UTC+8)。
    #[test]
    fn golden_timestamp_renders_midnight_utc_plus_8() {
        assert_eq!(
            TimeZone::AsiaShanghai.format_time(1_735_660_800_000),
            "2025-01-01 00:00:00"
        );
    }

    /// 纪元零点在 UTC+8 是 08:00。
    #[test]
    fn epoch_zero_is_eight_am_in_shanghai() {
        assert_eq!(TimeZone::AsiaShanghai.format_time(0), "1970-01-01 08:00:00");
    }

    /// **缺陷 D-2 的护栏**：把「安全区边界之内一致」与「边界之外已知不一致」
    /// 两件事同时钉死，避免将来有人误以为全天候等价，也避免有人悄悄改动常量。
    ///
    /// Java 侧实测（`verify-tmp/java/TzCheck2.java`，JDK 25 内置 tzdb）：
    /// ```text
    /// 694224000000  -> 1992-01-01 08:00:00 [+08:00]
    /// 694223999999  -> 1992-01-01 07:59:59 [+08:00]
    /// 578448000000  -> 1988-05-01 09:00:00 [+09:00]
    /// -3153600000000-> 1870-01-25 08:05:43 [+08:05:43]
    /// ```
    #[test]
    fn historical_dst_outside_contract_zone() {
        let zone = TimeZone::AsiaShanghai;

        // ---- 边界之内：必须与 Java 逐字一致 ----
        assert_eq!(
            zone.format_time(CONTRACT_SAFE_FROM_MILLIS),
            "1992-01-01 08:00:00",
            "安全区起点必须与 Java 的 +08:00 一致"
        );
        assert_eq!(
            zone.format_time(CONTRACT_SAFE_FROM_MILLIS - 1),
            "1992-01-01 07:59:59",
            "边界前 1 毫秒仍在 +08:00（1992 年已无 DST）"
        );

        // ---- 边界之外：已知差异，用测试记录而不是假装正确 ----
        // Java: 1988-05-01 09:00:00 [+09:00]（1988-04-17 至 09-11 为夏令时）
        assert_eq!(
            zone.format_time(578_448_000_000),
            "1988-05-01 08:00:00",
            "已知差异：Java 为 09:00:00（+09:00），本实现固定 +8 得 08:00:00"
        );
        // Java: 1991-08-24 14:00:00 [+09:00]（1991 年仍有 DST，止于 09-15）
        assert_eq!(
            zone.format_time(683_010_000_000),
            "1991-08-24 13:00:00",
            "已知差异：1991 年 DST 未复刻"
        );
        // Java: 1870-01-25 08:05:43 [+08:05:43]（1901 年前为地方平均时）
        assert_eq!(
            zone.format_time(-3_153_600_000_000),
            "1870-01-25 08:00:00",
            "已知差异：1901 年前的地方平均时未复刻"
        );
    }

    /// 负毫秒必须向下取整到前一秒，而不是向零截断。
    #[test]
    fn negative_millis_floor_to_previous_second() {
        assert_eq!(
            TimeZone::AsiaShanghai.format_time(-1),
            "1970-01-01 07:59:59"
        );
        assert_eq!(
            TimeZone::AsiaShanghai.format_time(-999),
            "1970-01-01 07:59:59"
        );
        assert_eq!(
            TimeZone::AsiaShanghai.format_time(-1000),
            "1970-01-01 07:59:59"
        );
        assert_eq!(
            TimeZone::AsiaShanghai.format_time(-1001),
            "1970-01-01 07:59:58"
        );
    }

    /// 闰年与月末边界（公历前推算法容易出错的地方）。
    #[test]
    fn calendar_boundaries() {
        let zone = TimeZone::AsiaShanghai;
        // 2000-02-29T00:00:00Z（闰日当天）→ 2000-02-29 08:00:00 (+8)
        assert_eq!(zone.format_time(951_782_400_000), "2000-02-29 08:00:00");
        // 2000-02-28T16:00:00Z → 2000-02-29 00:00:00 (+8)，验证闰日跨日
        assert_eq!(zone.format_time(951_753_600_000), "2000-02-29 00:00:00");
        // 1999-12-31T23:59:59Z → 2000-01-01 07:59:59 (+8)
        assert_eq!(zone.format_time(946_684_799_000), "2000-01-01 07:59:59");
        // 1970 年前的日期（负秒），1966-10-31T14:13:20Z → 22:13:20 (+8)
        assert_eq!(zone.format_time(-100_000_000_000), "1966-10-31 22:13:20");
    }

    /// `to_local_secs` 与偏移量的关系应自洽。
    #[test]
    fn local_secs_applies_offset() {
        let zone = TimeZone::AsiaShanghai;
        assert_eq!(zone.to_local_secs(0), 8 * 3600);
        assert_eq!(zone.to_local_secs(1_000), 8 * 3600 + 1);
        assert_eq!(zone.offset_seconds(), 28_800);
    }

    /// 时区 ID 解析：只接受已知固定偏移时区。
    #[test]
    fn parse_zone_ids() {
        assert_eq!(
            TimeZone::parse("Asia/Shanghai"),
            Some(TimeZone::AsiaShanghai)
        );
        assert_eq!(TimeZone::parse("UTC"), None);
        assert_eq!(TimeZone::parse("asia/shanghai"), None, "大小写敏感，与 ZoneId.of 一致");
        assert_eq!(TimeZone::parse(""), None);
    }

    /// null 时区必须映射为与 Java 完全相同的错误。
    #[test]
    fn null_zone_is_rejected() {
        let err = require_display_zone(None).expect_err("None 必须被拒绝");
        assert_eq!(err, LedgerError::NullDisplayZone);
        assert_eq!(err.to_string(), "displayZone must not be null");
        assert_eq!(
            require_display_zone(Some(TimeZone::AsiaShanghai)),
            Ok(TimeZone::AsiaShanghai)
        );
    }
}
