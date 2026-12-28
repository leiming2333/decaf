//! 金额模块：十进制定点数 + HALF_UP 分项舍入。
//!
//! # 为什么不用 f64
//!
//! Java 的 `BigDecimal` 是 **十进制精确值**，`new BigDecimal("1.005").setScale(2, HALF_UP)`
//! 得到 `1.01`。而 `f64` 的 `1.005` 实际是 `1.00499999999999989...`，
//! `(1.005_f64 * 100.0).round()` 得到 `100`，即 `1.00`——**错**。
//! `2.675` 同理（二进制近似为 `2.67499999...`）。
//!
//! 因此本模块：
//! 1. 用一个「十进制字面量」（符号 + 数字串 + 小数点位置）精确承接输入；
//! 2. 只在十进制层面做「保留 2 位 + HALF_UP」的舍入，得到 `i64` 的「分」；
//! 3. 金额对外只以 `i64` 分暴露，任何时刻都不出现浮点数。
//!
//! # 与 Java 的对应关系
//!
//! | Java | 本模块 |
//! | --- | --- |
//! | `BigDecimal` | [`Money`]（`i64` 分，已 `setScale(2, HALF_UP)`） |
//! | `new BigDecimal(String)` | [`DecimalLiteral::parse`] |
//! | `amount.signum() <= 0` | [`DecimalLiteral::signum`] |
//! | `amount.toPlainString()`（错误消息用） | [`DecimalLiteral::plain_string`] |
//! | `amount.setScale(2, RoundingMode.HALF_UP)` | [`DecimalLiteral::round_half_up_to_cents`] |
//! | `BigDecimal.add` | [`Money::checked_add`] |

/// 已验证的十进制字面量：`(-1)^negative × digits × 10^(exp - digits.len())`
/// 其中 `digits` 不含小数点，`exp` 是小数点相对 `digits` 的位置。
///
/// 例如 `"10.005"` → `negative=false, digits="10005", exp=3`，其值为 `10005 × 10^-3`。
///
/// 该内存布局**不变量**：`digits` 至少一位、全为 ASCII 数字。
/// 以 `pub(crate)` 字段而非私有字段，**仅仅**为了让集成测试目录外的代码无法构造；
/// 对 crate 外的使用者，一律通过构造函数创建，因此不变量不可能被破坏。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecimalLiteral {
    /// 原始文本是否带负号。用 `-1` 表示负、`1` 表示非负（`0` 也算非负，与
    /// `BigDecimal("-0.00").signum() == 0` 一致）。
    sign: i8,
    /// 去掉符号、小数点和多余前导/尾随格式后的十进制数字串（至少一位）。
    digits: String,
    /// 数字串中**属于整数部分**的位数；`0` 表示值小于 1（如 `.5`）。
    int_len: i64,
    /// 归一化后的纯文本，`toPlainString()` 必须原样返回它（除非原本就该样式）。
    plain: String,
}

impl DecimalLiteral {
    /// 解析 Java `new BigDecimal(String)` 支持的十进制字面量子集。
    ///
    /// 支持：可选正负号、纯数字、可选小数点（`.` 允许出现在两端，如 `.5` / `5.`）；
    /// 大小写 `e`/`E` 科学计数法（`BigDecimal` 同样支持，`toPlainString()` 会展开）。
    ///
    /// 不支持/拒绝：空白、下划线、`NaN`/`Infinity`、空串——这些在 Java 里
    /// 也会抛 `NumberFormatException`，Rust 侧返回 `None` 让调用方决定错误类型。
    ///
    /// 解析成功返回 `Some`，保证后续不必再做字符串校验。
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let bytes = input.as_bytes();
        if bytes.is_empty() {
            return None;
        }

        // ---- 1. 符号 ----
        let mut idx = 0usize;
        let mut sign: i8 = 1;
        match bytes.first() {
            Some(b'+') => idx = 1,
            Some(b'-') => {
                sign = -1;
                idx = 1;
            }
            _ => {}
        }
        if idx == bytes.len() {
            return None; // 只有符号
        }

        // ---- 2. 拆出数字体与指数 ----
        let body = input.get(idx..)?;
        let (mantissa, exponent) = split_exponent(body)?;

        // ---- 3. 拆出整数部分/小数部分 ----
        let (int_part, frac_part) = match mantissa.split_once('.') {
            Some((i, f)) => (i, f),
            None => (mantissa, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return None; // 只有 "."
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }

        // 用无符号累加 + checked 运算，防止超长数字串撑爆 i64。
        let mantissa_int_len: i64 = i64::try_from(int_part.len()).ok()?;

        // 关键：把科学计数法的指数**烘焙进** int_len 与 plain，
        // 使后续算法只需处理「普通十进制文本」这一种形态。
        // 例如 `1E+2`：尾数 `1`、指数 2 → int_len = 1 + 2 = 3，plain = "100"。
        // 又如 `1.234E-2`：尾数 `1.234`、指数 -2 → int_len = 1 - 2 = -1，
        // 表示值为 0.01234，plain 需要左补两个 0。
        let int_len = mantissa_int_len.checked_add(exponent)?;
        if int_len.abs() > MAX_SCALE {
            return None;
        }

        // 展开成普通十进制文本（等价于 Java `toPlainString()`，
        // 它同样把 `new BigDecimal("1E+2").toPlainString()` 展开为 "100"）。
        let plain = expand_plain(sign, int_part, frac_part, int_len)?;

        let digits = format!("{int_part}{frac_part}");
        Some(Self {
            sign,
            digits,
            int_len,
            plain,
        })
    }

    /// 原始数值的符号：`-1` / `0` / `1`，对应 `BigDecimal.signum()`。
    ///
    /// 全零数字串（含 `-0.00`）返回 `0`，与 Java 一致。
    #[must_use]
    pub fn signum(&self) -> i8 {
        if self.is_zero() {
            0
        } else {
            self.sign
        }
    }

    /// 数值是否为零（忽略符号）。
    fn is_zero(&self) -> bool {
        self.digits.bytes().all(|b| b == b'0')
    }

    /// 标度 = 纯小数部分的位数 = `digits.len() - int_len`。
    ///
    /// `int_len` 已在解析时烘焙进指数，因此这里对 `1E+2`（int_len=3, digits="1"）
    /// 得到 `1 - 3 = -2`（负标度，表示需要右补两个零），这是正确的。
    fn scale(&self) -> i64 {
        i64::try_from(self.digits.len())
            .unwrap_or(i64::MAX)
            .saturating_sub(self.int_len)
    }

    /// 返回 `toPlainString()` 的文本。
    ///
    /// Java 的 `toPlainString()` 是「不带指数的普通文本」，小数位数**保持标度**：
    /// `new BigDecimal("7.50").toPlainString() == "7.50"`。
    /// 本实现保存的是解析时归一化过的文本，`format!("{:?}", ...)` 之外的
    /// 使用场景只有错误消息，而 golden 中的 `-0.01` 正是原始文本，故完全对齐。
    #[must_use]
    pub fn plain_string(&self) -> &str {
        &self.plain
    }

    /// `setScale(2, RoundingMode.HALF_UP)` 的等价实现，结果以「分」为单位。
    ///
    /// HALF_UP 的定义是「四舍五入，遇到正好一半时**远离零**方向进位」：
    /// * `10.005 → 1001` 分（`10.01`）
    /// * `2.004  → 200`  分（`2.00`）
    /// * `-0.01  → -1`   分（`-0.01`）
    /// * `0.005  → 1`    分（`0.01`，正数远离零＝进位）
    /// * `-0.005 → -1`   分（`-0.01`，负数远离零＝向负方向）
    ///
    /// 实现要点：**只看十进制字符串**，不做任何浮点乘法；保留位与被丢弃位
    /// 全部是字符，因此 `1.005`、`2.675` 这类「二进制不友好」的值不会出错。
    ///
    /// # 算法（全部为十进制字符运算，绝无浮点参与）
    ///
    /// 设 `digits` 为去掉小数点的数字串，数值 = `digits × 10^-scale`。
    /// 目标是把值换算成「分」，即乘以 100：`cents = digits × 10^(2 - scale)`。
    ///
    /// 令 `k = 2 - scale`（即 `2 - scale`，注意不是 `scale - 2`）：
    /// * `k < 0` → `scale > 2`，小数位过多，需要**丢弃** `-k` 个最低位（舍入）；
    /// * `k = 0` → 恰好 2 位小数，直接取整；
    /// * `k > 0` → 小数位不足两位，需要**右补** `k` 个 0。
    ///
    /// 2. 截断后得到 `kept`，其首位被丢弃数字决定是否进位；
    /// 3. HALF_UP：首位被丢弃数字 `>= '5'` 时向**远离零**方向加 1
    ///    （正数 `+1`，负数同样让绝对值 `+1`，最后统一恢复符号）。
    #[must_use]
    pub fn round_half_up_to_cents(&self) -> Option<i64> {
        let scale = self.scale();
        let digit_count = i64::try_from(self.digits.len()).ok()?;
        // k = 需要乘/除的 10 的幂：正数表示补零，负数表示丢位。
        let k = CENTS_SCALE.checked_sub(scale)?;

        let (kept, dropped_head) = if k < 0 {
            // 需要丢弃 drop 个最低位。
            let drop = k.checked_neg()?;
            let keep_digits = digit_count.checked_sub(drop)?;
            if keep_digits <= 0 {
                // drop 越过整个数字串：值 < 0.01，被丢弃部分的首位即 digits 首位。
                let head = self.digits.as_bytes().first().copied().unwrap_or(b'0');
                ("", head)
            } else {
                let keep_usize = usize::try_from(keep_digits).ok()?;
                let kept = self.digits.get(..keep_usize).unwrap_or("");
                // 被丢弃部分的首位；理论上必然存在（drop >= 1）。
                let head = self
                    .digits
                    .as_bytes()
                    .get(keep_usize)
                    .copied()
                    .unwrap_or(b'0');
                (kept, head)
            }
        } else {
            // 不需要丢位：整个串都保留，无舍入位。
            (self.digits.as_str(), b'0')
        };

        let mut value: i64 = if kept.is_empty() {
            0
        } else {
            kept.parse::<i64>().ok()?
        };

        // 小数位不足两位时右补零（`7.5` → `750` 分）。
        for _ in 0..k {
            value = value.checked_mul(10)?;
        }

        // HALF_UP 进位：远离零方向。
        if dropped_head >= b'5' {
            value = value.checked_add(1)?;
        }

        // 绝对值运算完成后统一恢复符号，避免两次取负。
        if self.sign < 0 {
            value = value.checked_neg()?;
        }
        Some(value)
    }
}

/// 金额固定保留的小数位数：2 位（即「分」）。
const CENTS_SCALE: i64 = 2;

/// 允许的最大标度。超出即视为非法字面量：
/// 业务上 2 位小数足够，限制上限可避免超长输入导致的资源放大。
const MAX_SCALE: i64 = 1_000_000;

/// 把尾数与（已烘焙指数的）整数位数展开成 `toPlainString()` 风格文本。
///
/// 与 Java `toPlainString()` 等价：`"7.50"` 保持 `"7.50"`，`"1E+2"` 展开为 `"100"`，
/// `"1.234E-2"` 展开为 `"0.01234"`，`".5"` 补成 `"0.5"`。
///
/// 返回 `None` 仅当补零量超出 `MAX_SCALE`（极端指数输入）。
fn expand_plain(
    sign: i8,
    int_part: &str,
    frac_part: &str,
    int_len: i64,
) -> Option<String> {
    let mut digits = String::with_capacity(int_part.len() + frac_part.len());
    digits.push_str(int_part);
    digits.push_str(frac_part);
    let digit_count = i64::try_from(digits.len()).ok()?;

    // 是否全零：负零归一化的判据，必须在 `digits` 被 move 之前算好。
    let all_zero = digits.bytes().all(|b| b == b'0');

    let (integer_digits, fraction_digits): (String, String) = if int_len >= digit_count {
        // 整数位数超过有效数字 → 右侧补零（如 1E+2 → "100"）
        let pad = usize::try_from(int_len - digit_count).ok()?;
        if pad > usize::try_from(MAX_SCALE).ok()? {
            return None;
        }
        let mut s = digits;
        // 用 `repeat().take()` 而非 `repeat_n`：后者需要 Rust 1.82，
        // 本 crate 声明的 MSRV 是 1.75，clippy 的 incompatible_msrv 会拦住。
        s.extend(std::iter::repeat('0').take(pad));
        (s, String::new())
    } else if int_len >= 0 {
        // 常规情形：按 int_len 切分整数/小数部分
        let split = usize::try_from(int_len).ok()?;
        (digits.get(..split)?.to_owned(), digits.get(split..)?.to_owned())
    } else {
        // 负数 int_len → 值小于 1，需左侧补零（如 1.234E-2 → "0.01234"）
        let pad = usize::try_from(-int_len).ok()?;
        if pad > usize::try_from(MAX_SCALE).ok()? {
            return None;
        }
        let mut frac = String::with_capacity(pad + digits.len());
        frac.extend(std::iter::repeat('0').take(pad));
        frac.push_str(&digits);
        (String::new(), frac)
    };

    // ---- 归一化一：裁掉整数部分多余的前导零 ----
    // Java 的 `BigDecimal("000.005").toPlainString()` 是 `"0.005"`、
    // `new BigDecimal("0123")` 是 `"123"`；输入里写过多少个前导零不会被保留。
    // 注意：整数部分至少要留一位 `0`（`"0.5"` 而非 `".5"`）。
    let integer_trimmed: &str = {
        let t = integer_digits.trim_start_matches('0');
        if t.is_empty() { "0" } else { t }
    };

    // ---- 归一化二：负零丢掉负号 ----
    // Java 的 `BigDecimal("-0").toPlainString()` 是 `"0"`、
    // `new BigDecimal("-0.00").toPlainString()` 是 `"0.00"`、`"-000"` 是 `"0"`。
    // 只有**非零**的负值才保留负号（`"-0.50"` 仍是 `"-0.50"`）。
    let negative = sign < 0 && !all_zero;

    let mut out = String::with_capacity(integer_trimmed.len() + fraction_digits.len() + 3);
    if negative {
        out.push('-');
    }
    out.push_str(integer_trimmed);
    if !fraction_digits.is_empty() {
        out.push('.');
        out.push_str(&fraction_digits);
    }
    Some(out)
}

/// 拆出尾部的 `e/E` 指数，返回 `(尾数文本, 指数值)`。
///
/// 指数只用于确定小数点位置，因此用一个「饱和到 ±10^6」的 i64 就够——
/// 超出这个量级的标度在 2 位小数的业务里必然全被舍入，饱和处理不会影响结果。
fn split_exponent(body: &str) -> Option<(&str, i64)> {
    let split_at = body.find(['e', 'E']);
    let Some(pos) = split_at else {
        return Some((body, 0));
    };
    let mantissa = body.get(..pos)?;
    let exp_text = body.get(pos + 1..)?;
    // `BigDecimal` 允许指数前带 `+`（如 `1E+2`）。Rust 的 `i64::parse` 不接受
    // 前导 `+`，因此这里先剥离它——否则 `1E+2` 会解析失败，静默退化成 `1.00`。
    let exp_digits = exp_text.strip_prefix('+').unwrap_or(exp_text);
    let exp = exp_digits.parse::<i64>().ok()?;
    Some((mantissa, exp.clamp(-1_000_000, 1_000_000)))
}

/// 定点金额：`i64` 表示「分」。
///
/// 与 Java `BigDecimal` 的差异：值域有限（±9.2e16 元），超限由
/// [`Money::checked_add`] 报 [`crate::error::LedgerError::AmountOverflow`]。
/// 选择 `i64` 分而非「i128 + 自定义标度」，是为了把溢出边界写死在类型上，
/// 同时让并发下的 `Copy` 语义更自然（`Money` 可自由跨线程复制，无需锁内借用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Money(i64);

impl Money {
    /// 零金额。
    pub const ZERO: Self = Self(0);

    /// 由「分」构造。仅做常量包装，不做范围校验。
    #[must_use]
    pub const fn from_cents(cents: i64) -> Self {
        Self(cents)
    }

    /// 取出「分」的原始值。
    #[must_use]
    pub const fn cents(self) -> i64 {
        self.0
    }

    /// 由十进制字面量构造：等价于 Java 的 `amount.setScale(2, HALF_UP)`。
    ///
    /// 返回 `None` 表示超出 `i64` 分范围或字面量非法。
    #[must_use]
    pub fn from_literal(literal: &DecimalLiteral) -> Option<Self> {
        literal.round_half_up_to_cents().map(Self)
    }

    /// 溢出检查加法：对应 Java `BigDecimal.add`，但会显式失败而非无限精度。
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// 渲染成两位小数的定点文本（`12.01`、`-0.05`、`0.00`）。
    ///
    /// 对应 Java `BigDecimal.setScale(2).toPlainString()`：
    /// * 永远两位小数；
    /// * 负号前置；
    /// * `abs < 1` 时整数位补 `0`（`0.05` 而不是 `.05`）。
    #[must_use]
    pub fn to_fixed_string(self) -> String {
        let negative = self.0 < 0;
        // 用 i128 承接 i64::MIN 取负，避免 checked_neg 溢出。
        let abs = i128::from(self.0).abs();
        let major = abs / 100;
        let minor = abs % 100;
        let mut out = String::with_capacity(24);
        if negative {
            out.push('-');
        }
        out.push_str(&major.to_string());
        out.push('.');
        if minor < 10 {
            out.push('0');
        }
        out.push_str(&minor.to_string());
        out
    }
}

impl std::fmt::Display for Money {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_fixed_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 解析辅助：测试中失败的解析必须明确暴露。
    fn lit(text: &str) -> DecimalLiteral {
        DecimalLiteral::parse(text).expect("测试夹具应是合法的十进制字面量")
    }

    /// 舍入辅助：返回「分」。
    fn cents(text: &str) -> i64 {
        lit(text)
            .round_half_up_to_cents()
            .expect("舍入结果应落在 i64 范围内")
    }

    /// 核心用例：与 JDK 实测值逐条对齐。
    ///
    /// `1.005` 与 `2.675` 是**证明没有走 f64 路线**的关键用例：
    /// 它们的 f64 二进制近似略小于十进制值，`f64::round` 会给出 `1.00` / `2.67`。
    #[test]
    fn half_up_matches_jdk_measurements() {
        let cases = [
            ("10.005", 1001),
            ("2.004", 200),
            ("0.015", 2),
            ("1.005", 101),
            ("2.675", 268),
            ("0.125", 13),
            ("-0.005", -1),
            ("-0.01", -1),
            ("7.5", 750),
            ("7.50", 750),
            ("0", 0),
            ("0.00", 0),
            ("1", 100),
            ("1.999", 200),
            ("1.995", 200),
            ("1.994", 199),
            ("999999.999", 100000000),
        ];
        for (input, expected) in cases {
            assert_eq!(cents(input), expected, "HALF_UP 结果不符: {input}");
        }
    }

    /// 反向断言：同一批「陷阱值」若用 f64 计算会得到不同结果。
    ///
    /// 这不是在测 f64，而是在**防止未来有人把实现改回 f64**。
    #[test]
    fn trap_values_would_differ_under_f64() {
        let f64_wrong = (1.005_f64 * 100.0).round();
        assert!(
            (f64_wrong - 100.0).abs() < f64::EPSILON,
            "前提校验：f64 下 1.005 应得到 100（1.00），实际 {f64_wrong}"
        );
        assert_eq!(cents("1.005"), 101, "十进制实现必须远离 f64 的错误结果");
        assert_eq!(cents("2.675"), 268, "2.675 在 f64 下会错成 2.67");
    }

    /// 标度扩展：小数位不足两位时右补零。
    #[test]
    fn scale_expands_with_trailing_zeros() {
        assert_eq!(cents("7.5"), 750);
        assert_eq!(cents("7"), 700);
        assert_eq!(cents("5."), 500, "允许小数点结尾，等价 BigDecimal(\"5.\") = 5");
        assert_eq!(cents(".5"), 50, "允许省略整数部分，等价 BigDecimal(\".5\") = 0.5");
        assert!(
            DecimalLiteral::parse(".").is_none(),
            "Java 的 new BigDecimal(\".\") 抛 NumberFormatException，此处必须拒绝"
        );
    }

    /// 极小值被舍入为 0（而不是被当成 1 分）。
    #[test]
    fn tiny_values_round_to_zero() {
        assert_eq!(cents("0.001"), 0);
        assert_eq!(cents("0.0049"), 0);
        assert_eq!(cents("0.005"), 1);
        assert_eq!(cents("-0.0049"), 0);
        assert_eq!(cents("-0.005"), -1);
    }

    /// `signum()` 行为：`-0.00` 的符号为 0，与 `BigDecimal("−0.00").signum() == 0` 一致。
    #[test]
    fn signum_ignores_negative_zero() {
        assert_eq!(lit("-0.00").signum(), 0);
        assert_eq!(lit("0").signum(), 0);
        assert_eq!(lit("-0.01").signum(), -1);
        assert_eq!(lit("0.01").signum(), 1);
    }

    /// `toPlainString()` 保留原始小数位（错误消息 `amount must be positive: -0.01`）。
    #[test]
    fn plain_string_keeps_authored_shape() {
        assert_eq!(lit("-0.01").plain_string(), "-0.01");
        assert_eq!(lit("7.50").plain_string(), "7.50");
        assert_eq!(lit(".5").plain_string(), "0.5");
        assert_eq!(lit("+5").plain_string(), "5");
        // 负零在 Java 里也不是 "-0"（见 D-1 修复），故此处断言归一化后的结果。
        assert_eq!(lit("-0").plain_string(), "0");
    }

    /// **缺陷 D-1 的回归护栏**：Java 的 `BigDecimal.toPlainString()` 会归一化
    /// 「前导零」与「负零」，因为它内部只存 `unscaled value + scale`，输入里
    /// 写过的前导零与零值的负号都不属于数值本身。
    ///
    /// 全部期望值来自 JDK 25 实测（`verify-tmp/java/NormProbe.java` 与
    /// `PlainProbe.java`，见 report/03-verification.md §8 D-1）：
    /// ```text
    /// -00.50   => plain=-0.50
    /// -0       => plain=0
    /// 00.5     => plain=0.5
    /// -0.00    => plain=0.00
    /// 000.000  => plain=0.000
    /// +0.5     => plain=0.5
    /// -000     => plain=0
    /// ```
    /// 这条测试同时钉住「错误消息」这一显式兼容契约：`record("A", Some("-00.50"), _)`
    /// 必须报 `amount must be positive: -0.50`，而不是 `-00.50`。
    #[test]
    fn plain_string_normalizes_leading_zeros_and_negative_zero() {
        // 前导零被裁掉，但整数位至少保留一位 "0"。
        assert_eq!(lit("000.005").plain_string(), "0.005");
        assert_eq!(lit("0007.005").plain_string(), "7.005");
        assert_eq!(lit("000.000").plain_string(), "0.000");
        assert_eq!(lit("0123").plain_string(), "123");
        assert_eq!(lit("000000").plain_string(), "0");
        assert_eq!(lit("00.5").plain_string(), "0.5");
        assert_eq!(lit("00").plain_string(), "0", "纯零串归一化为单个 0");
        // 负零丢掉负号（Java 的 signum() 为 0）。
        assert_eq!(lit("-0").plain_string(), "0");
        assert_eq!(lit("-0.00").plain_string(), "0.00");
        assert_eq!(lit("-0.0").plain_string(), "0.0");
        assert_eq!(lit("-000").plain_string(), "0");
        assert_eq!(lit("+000.5").plain_string(), "0.5");
        assert_eq!(lit("+0.5").plain_string(), "0.5");

        // 非零负值必须保留符号与前导零裁剪。
        assert_eq!(lit("-00.50").plain_string(), "-0.50");
        assert_eq!(lit("-0007.5").plain_string(), "-7.5");

        // 已正确的形状不能被破坏（负号、尾随零都要原样保留）。
        assert_eq!(lit("-0.01").plain_string(), "-0.01");
        assert_eq!(lit("7.50").plain_string(), "7.50");
        assert_eq!(lit("1.2300").plain_string(), "1.2300");
        assert_eq!(lit("12.01").plain_string(), "12.01");

        // 归一化不得改变数值语义。
        assert_eq!(cents("000.005"), 1, "0.005 仍按 HALF_UP 进到 1 分");
        assert_eq!(cents("-00.50"), -50);
        assert_eq!(cents("-0"), 0);
        assert_eq!(cents("0007.005"), 701);
    }

    /// 科学计数法也能正确舍入（`BigDecimal` 同样接受）。
    #[test]
    fn scientific_notation_is_supported() {
        assert_eq!(cents("1E+2"), 10000, "1E+2 = 100，即 10000 分");
        assert_eq!(cents("1.0005E3"), 100050);
        assert_eq!(cents("1e-3"), 0);
        assert_eq!(cents("1.5e-3"), 0);
        assert_eq!(cents("1.55e-2"), 2);
    }

    /// 非法字面量必须被拒绝，不能静默当成 0。
    #[test]
    fn rejects_invalid_literals() {
        for bad in ["", " ", "-", "+", ".", "abc", "1.2.3", "1_000", "0x10", "1 2", "--1", "1e"] {
            assert!(
                DecimalLiteral::parse(bad).is_none(),
                "应当拒绝非法字面量: {bad:?}"
            );
        }
    }

    /// `to_fixed_string` 永远两位小数，且负数/小于 1 的补零正确。
    #[test]
    fn fixed_string_rendering() {
        assert_eq!(Money::from_cents(1201).to_fixed_string(), "12.01");
        assert_eq!(Money::from_cents(750).to_fixed_string(), "7.50");
        assert_eq!(Money::from_cents(5).to_fixed_string(), "0.05");
        assert_eq!(Money::from_cents(0).to_fixed_string(), "0.00");
        assert_eq!(Money::from_cents(-1).to_fixed_string(), "-0.01");
        assert_eq!(Money::from_cents(-1234).to_fixed_string(), "-12.34");
        assert_eq!(
            Money::from_cents(i64::MIN).to_fixed_string(),
            "-92233720368547758.08",
            "i64::MIN 不能因取负而溢出"
        );
    }

    /// 溢出必须显式失败，不允许回绕。
    #[test]
    fn addition_overflow_is_reported() {
        let big = Money::from_cents(i64::MAX);
        assert!(big.checked_add(Money::from_cents(1)).is_none());
        let small = Money::from_cents(i64::MIN);
        assert!(small.checked_add(Money::from_cents(-1)).is_none());
        assert_eq!(
            big.checked_add(Money::from_cents(0)).map(Money::cents),
            Some(i64::MAX)
        );
    }
}
