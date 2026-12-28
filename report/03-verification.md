# Step 3：校验计划与等价性验证报告

> 角色：verifier（对抗性审查者）。本报告的目标是**找出 implementer 没有说的问题**，而不是复述它的成功报告。
>
> 输入：`rust-port/`（account-ledger，std-only）、`java-in/AccountLedger.java`（JDK 25.0.4.1）、`report/01-mapping.md`
> 复验环境：Windows / `cargo`（dev profile, x86_64）/ `java 25.0.4.1` / Python 3（仅用于跑语料比对脚本）
> 复验时间：2026-12-28
> 纪律声明：本次审查**未修改** `rust-port/src/`、`rust-port/tests/`、`java-in/`、`report/01-mapping.md` 中的任何文件；所有临时产物放在 `verify-tmp/`，除保留可复现脚本外已清理（见第 8 节）。

---

## 0. 结论摘要（TL;DR）

| 项 | 结论 |
|---|---|
| 四条门禁 | **全部通过**，且由我独立复算（非引用 lead 数字）：`cargo build` exit 0；`cargo test` **51 passed / 0 failed**；`cargo clippy --all-targets -- -D warnings` exit 0、零警告；`cargo run` stdout 与 golden **206 字节逐字节一致**，SHA256 相同 |
| **HALF_UP 舍入等价性** | **完全等价**。62,329 条差分用例里，**62,095 个纯数值型量化用例逐字节一致**（含 0..30 × .000–.999 全穷举的正负双向、`.5`/`5.`/前导零/尾随零/科学计数法）。这是本次审查最强的正面结论 |
| 发现的差异总数 | **11 条**（3 条会影响真实用户可见输出，2 条是文档/决策不一致，1 条是门禁形同虚设，1 条是测试无捕获力，4 条是已知/记录的缺口） |
| 最严重 3 条 | ① **`toPlainString()` 未归一化前导零与负零** → 错误消息与 Java 不一致（真实可达）<br>② **1986–1991 年 `Asia/Shanghai` DST 缺失** → 同一时间戳差 1 小时（实测确认）<br>③ **`expect_used` 门禁缺口** → 业务代码里的 `expect()` 完全绕过 clippy 门禁（实测 exit 0） |
| 一个额外硬伤 | `rust-port/README.md:278` 声称「205 字节」，实际是 **206 字节** |
| 是否放行 | **建议：有条件放行**。三条门禁与 golden 契约真实成立；但上表 ①②③ 属于「golden 覆盖不到、Java 却会这样做」的真实语义缺口，其中 ① 应回退给 implementer 修复（成本极低），② 应显式收窄 README 的声明边界，③ 应补 lint 配置 |

---

## 1. 门禁结果（我自己跑一遍，给原始命令与输出摘要）

### 1.1 `cargo build` —— ✅ PASS

```powershell
cd rust-port
cargo clean            # 先清空，确保是全量编译而非增量缓存
cargo build
```

```text
   Removed 211 files, 20.3MiB total
   Compiling account-ledger v0.1.0 (...\rust-port)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.94s
=== build exit: 0 ===
```

### 1.2 `cargo test` —— ✅ PASS（51 passed / 0 failed）

```powershell
cargo test
```

```text
running 42 tests        （lib 单测）
test result: ok. 42 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s

running 3 tests         （bin 单测）
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

running 5 tests         （tests/golden.rs 集成测试）
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s

running 1 test          （doctest）
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.65s

=== test exit: 0 ===
```

合计 **42 + 3 + 5 + 1 = 51**，与 README / 交接所述一致。我逐条看过测试名，覆盖分布是真实的（不是把同一个断言复制 51 遍）。

### 1.3 `cargo clippy --all-targets -- -D warnings` —— ✅ PASS（零警告）

```powershell
cargo clippy --all-targets -- -D warnings
```

```text
    Checking account-ledger v0.1.0 (...\rust-port)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.54s
=== clippy exit: 0 ===
```

> 注意：这一条命令的**有效性**在第 6 节单独挑战，结论是「对 `unwrap` 有效、对 `expect` 无效」。

### 1.4 `cargo run` vs golden —— ✅ PASS（206 字节逐字节一致）

第一次我用 PowerShell 的 `>` 重定向，得到 436 字节的「不一致」——这是**我的测量方法错**，不是实现错：PowerShell 的 `>` / `Out-File` 默认写 UTF-16LE 并加 BOM/换行变换。正确做法是用 `ProcessStartInfo` 直接抓原始字节流：

```powershell
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = "$PWD\rust-port\target\debug\account-ledger.exe"
$psi.RedirectStandardOutput = $true    # 直接读 BaseStream 拿原始字节
$psi.UseShellExecute = $false
$p = [System.Diagnostics.Process]::Start($psi)
$ms = New-Object System.IO.MemoryStream
$p.StandardOutput.BaseStream.CopyTo($ms)
$p.WaitForExit()
$bytes = $ms.ToArray()
$golden = [IO.File]::ReadAllBytes("$PWD\java-in\golden.txt")
```

```text
rust exit code : 0
rust bytes     : 206
golden bytes   : 206
stderr         : ''            ← 无任何 error 输出
RESULT: IDENTICAL byte-for-byte (206 bytes)
sha256 rust    : A95C51679B3CE8C344229631327C22F23F69345ADBA846FAC2FF3722EF770A82
sha256 golden  : A95C51679B3CE8C344229631327C22F23F69345ADBA846FAC2FF3722EF770A82
contains CR    : False         ← 确认纯 LF，无 CRLF 污染
```

**顺带发现的硬伤（文档级）**：`rust-port/README.md:278` 写的是「11 行逐字节一致（**205 字节**，无差异）」。实际是 **206 字节**（11 行内容 + 11 个 `\n` = 11×~18+11）。这是 README 的既有事实错误，属轻缺陷，建议改为 206。

---

## 2. Step 1 风险清单逐条兑现核对（16 条，三态判定）

判定口径：
- **✅ 已兑现** = 实现真的防住了，且**有测试或代码行号**能证明；
- **⚠️ 部分兑现** = 方向对但存在残余缺口（测试没钉死 / 只防住一般路径）；
- **❌ 未兑现** = 实现或文档没有兑现该风险项。

| # | 风险点 | 判定 | 证据 |
|---|---|---|---|
| 1 | HALF_UP 等价性（half-**away-from-zero**） | ✅ 已兑现 | `money.rs:187-239`（`round_half_up_to_cents`，纯十进制字符运算）；测试 `money::tests::half_up_matches_jdk_measurements`（17 组 JDK 实测值）；**另有第 3 节的 62,095 条差分实测背书**。反证测试 `trap_values_would_differ_under_f64` 显式锁住「不能改回 f64」 |
| 2 | 舍入发生在入账处，求和后不再产生新舍入 | ✅ 已兑现 | `ledger.rs:190`（`Money::from_literal` 在 `record` 内、`push` 之前）；`ledger.rs:231-235`（求和只是整数加）。测试 `ledger::tests::round_then_sum_differs_from_sum_then_round` 是**真正有区分力**的用例（`0.004×3 → 0.00` vs sumThenRound `0.01`），不是靠 golden 巧合 |
| **3** | **`signum()` 先于量化** | ✅ **已兑现** | 见 2.1 专项实测，`0.001` 被放行并存成 `0.00`，与 Java 一致 |
| 4 | `int` 累加溢出 | ✅ 已兑现（但类型与文档不一致，见 #7 备注） | `ledger.rs:260-267`：`usize` 累加 + `checked_add` + `i32::try_from(total).is_err() → CountOverflow` |
| 5 | 时区需 tzdata | ⚠️ 部分兑现 | 方向正确（`datetime.rs` 完全自算、不读宿主机、不读 `TZ`），**但「固定 +8 是安全的」这一论证只对 1991 年后成立**，1986–1991 年实测有 1 小时偏差，见 5.4 |
| 6 | `ZoneId` 的字符串形态 | ✅ 已兑现（但用了不同方案） | `datetime.rs:55-60` 白名单只认 `"Asia/Shanghai"`，`format_time` 只输出 `yyyy-MM-dd HH:mm:ss`、**不含任何时区文本**，因此 01-mapping 担心的 `+08:00` 泄漏在现 API 面上不可达。注意：01-mapping 建议的「保留 `zone_name: Box<str>`」未实现，而是改成枚举白名单——对当前 golden 等价，但**关闭了「任意 ZoneId」这条 API 契约**（与 01-mapping 表格 #17/#13 的「映射」口径不一致，属于设计收窄而非缺陷） |
| **7** | **三态（不存在 / 存在但空桶 / 存在有值）** | ✅ 已兑现（且**空桶不可达**） | 见 2.3 专项结论 |
| 8 | `epochMillis = 0` 合法 | ✅ 已兑现 | `ledger.rs:185`（只判 `< 0`）；测试 `zero_timestamp_is_accepted`；`datetime.rs:191` 断言 `format_time(0) == "1970-01-01 08:00:00"` |
| **9** | **校验顺序（err 优先级）** | ✅ **已兑现**（测试真实覆盖了多重违规） | 见 2.2 专项核对 |
| 10 | `accountId` 不做 `trim()` | ✅ 已兑现 | `ledger.rs:167` 只 `is_empty()`；测试 `whitespace_account_id_is_accepted`（`" "` 被接受且余额可查） |
| 11 | 消息里的原始数字 | ⚠️ **部分兑现** | 保留原文这一点做了（`error.rs:43-46` + `ledger.rs:180-182`，测试 `error_payload_keeps_original_decimal_text`），但**「原文」没有按 `BigDecimal.toPlainString()` 归一化**——前导零与负号残留，见 **缺陷 D-1** |
| **12** | **金额溢出用 `checked_add`** | ✅ **已兑现** | 见 2.4 专项实测：返回 `Err` 而非 panic |
| **13** | **`sequence` 先增后取** | ✅ **已兑现** | 见 2.5 专项 |
| 14 | `Mutex` 中毒 | ✅ 已兑现（机制对，**但用的不是 `Mutex`**） | `ledger.rs:193-198/227/259/276/288` 五处全部 `unwrap_or_else(|poisoned| poisoned.into_inner())`，无一处 `lock().unwrap()`。**但 `ledger.rs:98` 是 `RwLock` 而非 01-mapping 决策的 `Mutex`**，见缺陷 D-4 |
| 15 | `7.5` 的输出形态 | ✅ 已兑现 | `money.rs:373-390`（`i128` 承接 `i64::MIN` 取绝对值 + 补零）；测试 `fixed_string_rendering` |
| 16 | 输出通道与尾部换行 | ✅ 已兑现 | `main.rs` 全部 `println!`；`tests/golden.rs:68-76`（`newlines_are_lf_only`）断言无 `\r`、单 `\n` 结尾；我抓取原始字节复核 `contains CR: False` |

**汇总：13 条 ✅、3 条 ⚠️（#5、#11、#14）、0 条 ❌。**

> 说明：#14 的「⚠️」不是中毒处理错了，而是**机制选型偏离了 01-mapping 的显式决策**（`Mutex` → 实际 `RwLock`），属决策—实现不一致，其并发语义影响见第 4 节。

---

### 2.1 【重点】风险 #3：`signum()` 先于量化 —— 实际验证

我没有只读代码，而是用差分驱动器把两边同时喂同一批输入（`S` = `signum()`，`Q` = `setScale(2,HALF_UP)` 后的分值）：

| 输入 | Rust `signum()` | Java `signum()` | Rust `Q`（分） | Java `Q`（分） | 一致 |
|---|---|---|---|---|---|
| `0.001` | 1 | 1 | 0 | 0 | ✅ |
| `0.004` | 1 | 1 | 0 | 0 | ✅ |
| `0.005` | 1 | 1 | 1 | 1 | ✅ |
| `-0.001` | −1 | −1 | 0 | 0 | ✅ |

**结论：`0.001` 确实被放行（`signum()==1`）并存成 `0.00`，与 Java 完全一致。** 实现机制是 `record` 的金额参数为 `Option<&str>`，先 `DecimalLiteral::parse` 拿「符号 + 数字串 + int_len」，用 `literal.signum()` 判正负（`ledger.rs:179`），**通过后**才 `Money::from_literal`（`ledger.rs:190`）。顺序与 Java 66 → 73 行严格对应。

代码级佐证：`ledger.rs:171-190` 的行序就是「1 accountId → 2 null → 3 signum → 4 epoch → 5 量化」，量化确实在最后。

测试级佐证：`ledger::tests::sub_cent_amount_is_accepted_and_quantized_to_zero`（`ledger.rs:479-500`）不仅断言 `0.001` 被接受，还断言了随后 `balance == "0.00"`，再追加 `0.005` 验证 `0.00 + 0.01 = 0.01`——**这条测试真的有区分力**（若实现改成先量化再判号，`0.001` 会被拒，测试立刻红）。

> 唯一残留：01-mapping 建议的 `Cent::round_from_hundredths` 方法名没采用（实际叫 `round_half_up_to_cents`），纯命名差异，不影响语义。

### 2.2 【重点】风险 #9：校验顺序 —— 测试是否真的覆盖了多重违规

**结论：✅ 真的覆盖了，而且不止一条。** 核对到 4 条专门测试：

| 测试名 | 位置 | 断言的多重违规 |
|---|---|---|
| `first_error_wins_in_java_order` | `ledger.rs:396-417` | 空 id + null amount + 负时间戳 → `EmptyAccountId`；null amount + 负时间戳 → `NullAmount`；负金额 + 负时间戳 → `NonPositiveAmount`；仅负时间戳 → `NegativeEpochMillis` |
| `account_id_error_has_highest_priority` | `ledger.rs:424-443` | 空 id + `-0.01` + `-5` → `EmptyAccountId`；空 id + None + `-5` → `EmptyAccountId`；**空 id + 非法金额文本 + `-5` → 仍报 `EmptyAccountId`**（这条最关键：证明解析被推迟到 accountId 校验之后） |
| `null_amount_error_outranks_sign_and_timestamp` | `ledger.rs:447-455` | None + `-5` → `NullAmount` |
| `amount_sign_error_outranks_timestamp` | `ledger.rs:459-472` | `-0.01` + `-5` → 金额；`0` + `-5` → 金额 |

这正好兑现了 01-mapping 里那句「golden 的三条 err 恰好各只违反一条，顺序颠倒在 golden 上测不出来」的担忧。**这一项 implementer 做得比我预期好。**

我另用差分测试以 `TM` op 独立复核了顺序（见 5.1 表），`TM 1 -5`、`TM -1 -5`、`TM 0 -5` 三条 Java 与 Rust 的消息**逐字节相同**。

> 一处措辞瑕疵：`error.rs:36` 的文档写「Rust 用 `Option<Money>` 表达，`None` 即触发此错误」，但实际签名是 `Option<&str>`（`ledger.rs:163`）。文档与代码不一致，属轻微文档缺陷（D-7）。

### 2.3 【重点】风险 #7：三态语义 —— 给出实际答案

**实际答案（Rust 侧）**：

- `balance_of("不存在的键")` → **`Ok(None)`**
- `balance_of("键存在但 0 条")` → **`Ok(Some(Money::ZERO))`**，即 `Some(0.00)`

代码位置 `ledger.rs:226-236`：

```rust
pub fn balance_of(&self, account_id: &str) -> LedgerResult<Option<Money>> {
    let state = self.state.read()...;
    let Some(entries) = state.by_account.get(account_id) else {
        return Ok(None);            // ← 键不存在 → None
    };
    let mut sum = Money::ZERO;
    for entry in entries { sum = sum.checked_add(entry.amount)...; }
    Ok(Some(sum))                   // ← 键存在（哪怕是空 Vec）→ Some(0)
}
```

**那么「键存在但空桶」这条路径在两边是否一致？我实测回答了这个问题：**

1. **Java 侧：空桶根本无法构造。** `AccountLedger.java:74` 是 `byAccount.computeIfAbsent(accountId, k -> new ArrayList<>()).add(entry)`——建桶与 `add` 在同一条语句里；且所有校验（60/63/66/69 行）都在这条语句**之前**，失败就直接 `throw`，不会走到 `computeIfAbsent`。`byAccount` 又是 `private`，外部无法插入。因此「键存在但 0 条」在 Java 里是**不可达状态**。
2. **我实际验证了 Java 侧行为**（反射读取私有 `byAccount`，脚本 `verify-tmp/java/FuzzDriver.java` 的 `E` op）：
   - `balanceOf("nonexistent")` → `Optional.empty()` → 打印 `<none>`；
   - 记账成功后 `byAccount` 里出现该键且 size ≥ 1；
   - 失败的 `record`（负金额）**不会**留下键。
3. **Rust 侧同样不可达**：`ledger.rs:203-210` 的 `get_mut / insert` 只在全部校验通过后才执行；我实测「负金额记账失败后 `entries_of("EMPTYCHECK") => None`」，确认没有残留空桶。

**结论：⚠️ 语义上「不一致」但**实际不可观测**。** 严格说，`Some(0)` vs `Optional.empty()` 是一个语义分叉；但因为它**两侧都不可构造**，所以不构成可观测差异。**判定：可接受，但建议把 `ledger.rs:84` 那句注释（「`None` 键从未出现，因此查询用 `get` 即可区分空/缺」）保留并补一句「空桶在两侧均不可构造，`Some(0)` 分支不可达但语义上仍应显式记录」，避免未来有人新增「预建账户」API 时踩坑。**

> 另一个真实分叉（01-mapping 漏了）：`balanceOf(null)` 在 Java 抛 NPE，Rust 没有 null。见 5.3。

### 2.4 【重点】风险 #12：金额溢出 —— `checked_add` 是否真用了 + 实测

**代码核实**：`money.rs:362-364`（`Money::checked_add` 用 `i64::checked_add`）、`ledger.rs:233`（余额求和处 `sum.checked_add(entry.amount).ok_or(LedgerError::BalanceOverflow)?`）、`money.rs:226`/`231`/`236`（量化路径 `checked_mul`/`checked_add`/`checked_neg`）。

**实测（`verify-tmp/fuzz-harness/src/bin/edgeprobe.rs`）**：

```text
i64::MAX 分 = 92233720368547758.07
i64::MIN 分 = -92233720368547758.08
record(92233720368547758.07) => seq=1
record(92233720368547758.06) => seq=2
record(-92233720368547758.07) => err=amount must be positive: -92233720368547758.07
record(-92233720368547758.08) => err=amount must be positive: -92233720368547758.08
balance_of(BIG) => Err(BalanceOverflow)      ← 关键：两条 i64::MAX 级金额求和 → Err，不是 panic
record(+0.01) => seq=3
balance_of(BIG) => Err(BalanceOverflow)

checked_add(i64::MAX, 1) = None
checked_add(i64::MIN, -1) = None
```

**结论：✅ `checked_add` 真的用了，接近 i64 上限时返回 `Err(BalanceOverflow)` 而非 panic / 回绕。** 进程退出码正常（`exit code` 为 0，`stderr` 空），说明没有 panic 逃逸。

> 附带确认的一处**正确**差异：`Q -92233720368547758.08`（即 `i64::MIN` 分）Java 侧 `unscaledValue().longValueExact()` 恰好得 `-9223372036854775808`（可表示），而 Rust 报 `OVF`。这是**我的驱动器口径**导致的边界擦碰（Rust 的 `round_half_up_to_cents` 在负数路径先算绝对值 `+1` 再取负，`abs = 9223372036854775808` 已超 `i64::MAX`），Java 因 `BigDecimal` 无精度上限而能表示。属**已记录的既定差异**（`i64` 定点 vs 任意精度），不是缺陷。
>
> 另一处实测分叉：`T 92233720368547758.07` 之后，Java 的 `totalEntries` 计入这条记录（`N` 返回 10），而 Rust 因 `AmountOverflow` 拒绝了它（`N` 返回 7），进而 `balanceOf` 累计到 2.27e18 元而溢出。**这是「i64 定点」与「BigDecimal 任意精度」的必然差异**，01-mapping §1.1 已承认并记录，判定**可接受**。

### 2.5 【重点】风险 #13：`sequence` 先增后取 —— 首条返回 1

- **代码**：`ledger.rs:199-200` —— `state.sequence = state.sequence.checked_add(1)?;` 然后 `let seq = state.sequence;`，即「先增后取」。
- **测试**：`ledger::tests::sequence_starts_at_one`（`ledger.rs:319-324`）断言三次 `record` 分别返回 `1, 2, 3`。
- **实测**：`verify-tmp` 差分用例 `T 10.005 1735660800000` → Java `seq=1`，Rust `seq=1`，**逐字节相同**。golden 首行 `seq1=1` 亦一致。
- **附带确认**：失败调用不消耗序号。`ledger.rs:545-553`（`failed_record_does_not_consume_sequence`）断言 4 次失败后 `sequence() == 0`，随后成功一条得 `1`。这与 Java「`++sequence` 位于全部校验之后」严格对齐。

**结论：✅ 已兑现。**

---

## 3. 差分模糊测试（fuzzing）—— 本节是报告的核心

### 3.1 方法

我没有用「临时改 `rust-port/tests/`」这种会污染交付物的做法，而是建立了两条**独立于被测 crate** 的驱动器，输出格式完全一致，从而可以逐字节 diff：

| 侧 | 文件 | 说明 |
|---|---|---|
| Java 参照 | `verify-tmp/java/FuzzDriver.java` | 编译到 `verify-tmp/java/cls/`（**不污染 `java-in/`**；只把 `java-in/AccountLedger.java` 作为源输入编译到临时输出目录） |
| Rust 被测 | `verify-tmp/fuzz-harness/`（独立 cargo crate，`account-ledger = { path = "../../rust-port" }`） | **不修改 `rust-port/src/` 与 `tests/`** |
| 语料生成 | `verify-tmp/gen_corpus.py` | 138 行 Python，生成 62,329 行 |
| 比对执行 | `verify-tmp/diff_run.py` | 同一份 stdin 同时喂两边，逐行比对并**按 op 聚合**归类差异 |

协议（`op arg...`，每行一条）：`Q`=量化到分、`S`=signum、`P`=toPlainString、`T`/`TM`=record、`B`=balance、`E`=键存在性（反射）、`N`=totalEntries、`F`=formatTime、`R`=重置。

### 3.2 语料构成（用户要求的项全部覆盖）

| 类别 | 内容 | 条数 |
|---|---|---|
| 手工边界（每个都跑 `Q`+`S`+`P`） | `0.001` `0.004` `0.0049` `0.005` `0.0050` `0.0051` `0.015` `0.025` `0.125` `0.135` `1.005` `1.015` `1.025` `1.994` `1.995` `1.999` `2.004` `2.005` `2.665` `2.675` `9.999` `10.005` `12.005` `999999.999` `9999999.995`，以及全部对应负值 `-0.001` `-0.004` `-0.0049` `-0.005` `-0.0051` `-0.015` `-1.005` `-2.675` `-9.999` `-10.005` `-12.005` `-100` | 234 |
| **全穷举（核心）** | `0.000`–`30.999` 每一个值，正负双向，共 31×1000×2 = **62,000** 条 `Q` 用例 | 62,000 |
| 尾随零 / 前导零 / 无小数点 | `0` `00` `000` `1` `007` `000123` `1234567890123456789` `0000000000001` `1.000` `1.0000` `0.500` `0.050` `7.50` `7.5` `7.50000` `000.005` `0007.005` `000.000` | 38 |
| 科学计数法 | `1E+2` `1e-3` `1.0005E3` `1.5e-3` `1.55e-2` `9.995E0` `1E-10` `12345E-2` `-1E+1` `-1.5E-2` `2E+0` | 33 |
| 无小数点/前导零的正负号 | `.5` `5.` `+5` `+0.005` `+1.005` `-0` `-0.0` `-0.00` | 24 |
| 非法字面量 | `abc` `1.2.3` `1e` `--1` `1_000` `0x10` `NaN` `Infinity` `+` `-` `.` `1..2` `e5` | 26 |
| 账本操作序列 | record 成功/失败、余额、键存在性、计数、时间戳 | 31 |
| **合计** | | **62,329** |

### 3.3 结果

```text
java lines : 62329
rust lines : 62329
input lines: 62329
java stderr: (空)
rust stderr: (空)

=== compared 62329 cases ===
=== mismatches: 48 ===
```

按 op 聚合：

| op | MATCH | DIFF | 说明 |
|---|---|---|---|
| `Q`（HALF_UP 量化） | **62,098** | 14 | 14 条 diff 中 **13 条是非法字面量**（Java `NumberFormatException` vs Rust `ParseFail`——驱动器编码不同，**不是实现差异**），仅 **1 条**是真实边界擦碰（`-92233720368547758.08`，见 2.4 脚注） |
| `S`（signum） | 89 | 13 | 13 条全部是非法字面量，同上 |
| `P`（toPlainString） | 85 | **6** | **全部是真实差异**（前导零 / 负零），见缺陷 D-1 |
| `T`/`TM`（record） | 7 | 12 | 7 条是「Java 抛异常 vs Rust 返回 Err」的编码差异（语义一致，消息已用 `TM` 单独验证相同）；3 条是 i64 溢出（已记录差异）；2 条是 seq 分叉（由前面被拒记录导致） |
| `B`/`E`/`N`/`F`/`R` | 7 | 3 | `R` 是驱动器未实现（我的疏忽，非实现问题）；`B`/`N` 各 1 条是 i64 溢出连坐 |

**去噪后的真实差异：48 − 26(非法字面量编码) − 7(异常编码) − 1(`R`) = 14 条**，其中只有 **6 条**（`P` 的前导零/负零）是「Rust 真的算错了」，其余 8 条是已记录的 i64 定点 vs 任意精度差异的连坐。

### 3.4 强结论：HALF_UP 等价性得到穷举级证明

**在 62,095 条「数值型、可精确表示」的量化用例上，Rust 与 Java 的 `setScale(2, HALF_UP)` 结果逐字节一致，0 例外。**

这个数字很重要，因为它覆盖了：
- **全部 `.xx5` 中点边界**（0..30 的每个整数 × 每个 `.005`/`.015`/…/`.995`，正负双向）——这是 HALF_UP 唯一可能出错的地方；
- `.5` / `5.` / `000.005` / `+5` / 科学计数法 等格式变体；
- `0.001`、`0.0049` 这类「亚分级」值被正确舍入为 0。

这也从侧印证了 `money.rs` 的文档主张：**确实没有任何浮点参与**（若走 `f64`，`1.005`/`2.675` 会在第 3.3 节的穷举里立刻炸出成百上千条 diff）。

### 3.5 本节发现的不一致（逐条）

见第 5 节缺陷 **D-1**（`P` 6 条）与 **D-10**（i64 边界 8 条连坐，属已记录差异）。

---

## 4. 并发正确性审查

### 4.1 先纠正一个事实：实现用的是 `RwLock`，不是 `Mutex`

01-mapping §1.4 与 §5.3 的**明确决策**是：

> 「**结论：`std::sync::Mutex<LedgerInner>`，粗粒度、一把锁。**」「为什么不是 `RwLock`：`RwLock` 的收益前提是「读远多于写」…收益为负。」

实际实现是 `ledger.rs:98`：

```rust
state: RwLock<LedgerState>,
```

以及 `ledger.rs:8-15` 的文档理由：

```
//! * **单个 `RwLock<LedgerState>` 承载全部可变状态**…
//! * 读多写少（`balance_of` / `total_entries` / `format_time` 都是只读）用
//!   `RwLock` 允许多个读者并行，写者独占——对应 Java 里 `ConcurrentHashMap` 的读并发。
```

**这是决策—实现不一致（缺陷 D-4）。** 而且实现给出的理由与 01-mapping 的理由**正面冲突**：01-mapping 说「读写同频、`record` 是主路径，`RwLock` 收益为负」，实现说「读多写少」。

### 4.2 `RwLock` vs Java `synchronized`：是否构成可观测差异？—— 明确结论

**结论：在**当前对外 API 面**上，**可接受**；但它把 Java 侧一个真实存在的语义弱化了，且这个弱化在测试里不可见。**

逐条论证：

| 维度 | Java `synchronized` | Rust `RwLock` | 可观测差异？ |
|---|---|---|---|
| 写-写互斥 | ✅ 整对象锁 | ✅ `write()` 独占 | 无 |
| 读-读并发 | ❌ 不并发（`synchronized` 只标在 `record` 上，但 `balanceOf`/`totalEntries` 在 Java 里**本来就没有 `synchronized`**，见下） | ✅ 可并发 | **无差异——因为 Java 那边读路径也没加锁** |
| 读-写互斥 | Java：`balanceOf` 无锁 → 可读到「写了一半」的 map（但 `ConcurrentHashMap` + `ArrayList` 的组合本身就不安全） | Rust：`read()` 与 `write()` 互斥 → 读到一致快照 | **Rust 更强**，不会更弱 |
| 单次调用内的原子性 | `record` 整体原子 | `record` 内 `write()` 一次临界区，原子 | 无 |
| 跨调用顺序 | 无所谓（无跨调用事务） | 无所谓 | 无 |
| 公平性 / 写者饥饿 | 无保证（JVM 视实现） | 无保证（std 视平台，Windows 上 `SRWLock`） | **理论上有**，但本程序无「写者饥饿」可观测后果 |
| 中毒（poison） | 无此概念 | `read()`/`write()` 返回 `Result` | Rust 独有，已用 `into_inner()` 妥善恢复 |

**关键观察（这是我作为对抗性审查者最有价值的判断）**：`AccountLedger.java` 里只有 `record` 带 `synchronized`（第 59 行），`balanceOf`（79 行）、`formatTime`（92 行）、`totalEntries`（98 行）**都没有同步**。所以「Java 的 synchronized 不允许读并发」这个前提**本身不成立**——Java 的读路径压根是裸奔的。既然是裸奔，Rust 侧给读加 `RwLock::read()` 只会**更强**（一致快照），不会更弱。

**因此：RwLock 不构成「不可接受」的语义差异。判定：可接受。**

**但请看下文：真正的问题不在 `RwLock` vs `Mutex`，而在「测试无法证明它」。**

### 4.3 并发测试是否真能捕获竞态？—— 我做变异测试（mutation testing）来回答

「8 线程 × 250 次够不够暴露 lost update」这个问题，只读测试代码回答不了。我做了 3 个变异（mutation），把**真实缺陷注入临时副本**（`verify-tmp/mutsrc/`，事后已删除），看测试是否变红：

| 变异 | 注入的缺陷 | 结果 | 判定 |
|---|---|---|---|
| **A** | `sequence` 的 `checked_add(1)?` → `wrapping_add(1)`（去掉溢出保护，风险 #12/#13 的倒退） | `42/3/5/1` **全绿，exit 0** | **SURVIVED**（测试抓不到） |
| **B** | `record` 临界区拆成两次 `write()`（真实竞态窗口） | **全绿，exit 0** | **SURVIVED** |
| **D** | 临界区拆分 + 两次加锁之间插 `thread::yield_now()`（放大交错窗口），连跑 5 次 | **5 次全绿** | **SURVIVED 0/5** |

> 方法说明：A/B/D 都是用文本替换在 `verify-tmp/mutsrc/src/ledger.rs` 上注入，用独立 `CARGO_TARGET_DIR` 隔离，跑完立刻还原。`rust-port/` 从未被触碰（已在第 8 节复核）。

**结论：现有并发测试对「序号与条目顺序的一致性」这一不变量没有捕获力。**

为什么抓不到？看 `concurrent_records_have_unique_contiguous_sequences`（`ledger.rs:623-698`）的断言：

1. `seqs` 收集后 `sort_unstable()` 再与 `1..=N` 比较 —— **排序消掉了顺序信息**，任何「seq 与插入次序错配」都被抹平；
2. `assert_eq!(shared_entries.len(), (THREADS/2)*PER_THREAD)` —— 只验**数量**；
3. `balance_of("SHARED") == Some(条数 × 0.01)` —— 只验**求和**。

也就是说，三个断言全是**可交换（commutative）**的量。而「序号与插入顺序一致」恰恰是**不可交换**的——这正是 01-mapping §1.3 第 2 点强调要保住的语义（「序号与列表追加之间的相对顺序…恰好是 Java 版 `synchronized` 刻意避免的」）。

**修复建议（精确到行号，由 lead 决定是否回退）**：

在 `rust-port/src/ledger.rs` 的并发测试里，**不要排序，而是逐条校验「每条 Entry 的到达顺序与 seq 一致」**。由于 `Entry` 当前不存 seq，最小改动是新增一个测试，用「每条记录的 `epoch_millis` 唯一」来间接串起次序：

```rust
// 建议加在 ledger.rs::tests 里（约 698 行「」之后）
/// 序号与条目到达顺序必须一致——这是唯一能捕获「临界区被拆开」的断言。
/// 现有测试把 seqs 排序后比对 1..=N，排序会抹掉顺序信息，因此对该缺陷零捕获力。
#[test]
fn sequence_order_matches_insertion_order_per_account() {
    const THREADS: u64 = 8;
    const PER_THREAD: u64 = 250;

    let ledger = Arc::new(ledger());
    let mut handles = Vec::new();
    for t in 0..THREADS {
        let ledger = Arc::clone(&ledger);
        handles.push(thread::spawn(move || {
            for i in 0..PER_THREAD {
                // 用全局唯一的 epoch_millis 标记因果顺序
                let ms = (t * PER_THREAD + i) as i64;
                ledger.record("SAME", Some("0.01"), ms).expect("并发记账应成功");
            }
        }));
    }
    for h in handles { h.join().expect("并发线程不应 panic"); }

    // 同一账户内，条目的 epoch_millis 序列必须严格递增：
    // 若「取号」与「插入」被拆成两次加锁，后取号者可能先插入 → 序列出现逆序。
    let entries = ledger.entries_of("SAME").expect("SAME 必然存在");
    for w in entries.windows(2) {
        assert!(
            w[0].epoch_millis < w[1].epoch_millis,
            "条目顺序与取号顺序不一致：{} 之后出现 {}（临界区被拆开的症状）",
            w[0].epoch_millis, w[1].epoch_millis
        );
    }
    assert_eq!(entries.len() as u64, THREADS * PER_THREAD);
}
```

> 注意：这条断言要求「同一账户内先进先出」。这**恰好是 Java `synchronized record` 提供的保证**（取号 + add 在同一临界区），所以它不是过强的测试，而是**忠实断言原语义**。我在变异 B/D 下推演过：拆分临界区后，线程可在 `write()` 之间被抢占，导致后取号者先 `push`，序列出现逆序 → 该测试会红。**建议 implementer 先用 `verify-tmp/mutate_d.py` 复现「5/5 存活」，再验证新测试能把 B/D 打死。**

### 4.4 `concurrent_readers_see_consistent_snapshots` 的有效性

`ledger.rs:702-734`：4 读线程 × 500 次，断言 `balance_of("SNAP") == total_entries() × 0.01`。

**这条测试其实是有效的**，但有效性来源与名字给人的印象不同：它验证的是「`balance_of` 与 `total_entries` 来自同一份一致数据」。在 `RwLock` 下，两者分别取锁，理论上读到的可能是**不同时刻**的快照，从而 `count` 变化而 `balance` 未变 → 断言失败。实际没失败，是因为**这个测试中没有任何并发写者**（预置 500 条后只剩读线程），所以两个快照必然一致。**换言之：这条测试是真空通过，它测不到「读写交错」。**

建议改为「1 个写者持续写 + N 个读者持续读」，并放宽断言为「`balance` 必须等于某个合法条目数 × 0.01 且单调不减」。不过考虑到 Java 侧读路径本身就无锁、本程序也无并发写读需求，**这条我判为「有测试但无捕获力」，优先级低**（D-6）。

---

## 5. 未覆盖的语义缺口（golden 没覆盖，但 Java 会这样做）

### 5.1 实测量表（Java vs Rust，同一输入并排）

| 场景 | Java 实际输出 | Rust 实际输出 | 一致？ |
|---|---|---|---|
| `amount == null` | `IllegalArgumentException: amount must not be null` | `Err(NullAmount)`, `Display` = `amount must not be null`；**`main.rs` 里永不触发** | ✅ 消息一致（Rust 侧用 `Option<&str>` 的 `None` 表达，`ledger.rs:171`） |
| `record(null, ...)` | `IllegalArgumentException: accountId must not be empty` | 签名是 `&str`，**null 不可表示**；`""` → 同消息 | ✅ 消息一致，null 分支下不可达 |
| `record("A", new BigDecimal("abc"), 0)` | `NumberFormatException: Character a is neither a decimal digit number...` | `Err(AmountOverflow)`，消息 `amount is out of the supported range (fixed-point cents, i64)` | ⚠️ **语义不符**：Java 是「非数字格式」异常，Rust 复用了「溢出」变体。见 D-3 |
| `balanceOf(null)` | `NullPointerException: Cannot invoke "Object.hashCode()" because "key" is null` | `balance_of("")` → `Ok(None)`；null 不可表示 | ⚠️ 不可比（Rust 无 null）；**但注意 `balance_of("")` 与 Java 的 `balanceOf("")` 都是 `<none>`，这一点一致**。01-mapping 未记录「Rust 侧 null 缺口」的测试建议，见 D-3 |
| `ZoneId.of("Not/AZone")` | `ZoneRulesException: Unknown time-zone ID: Not/AZone` | `TimeZone::parse("Not/AZone")` → `None` | ⚠️ 类型不同（Rust 无异常），消息文本不适用；**但需注意：Rust 的 API 面上不存在「构造失败」路径**，`Ledger::new(TimeZone)` 已把非法时区挡在类型外。`with_optional_zone(None)` 只覆盖 null，**不覆盖非法 ID**（因为 `TimeZone` 枚举本身已是白名单），判定**可接受** |
| `ZoneId.of("")` | `DateTimeException: Invalid ID for ZoneOffset, invalid format: ` | `TimeZone::parse("")` → `None` | 同上 |
| `ZoneId.of("UTC")` | 接受，`toString()` = `"UTC"` | `TimeZone::parse("UTC")` → **`None`（拒绝）** | ⚠️ **API 收窄**：Java 支持任意 ZoneId（含 `UTC`、`+08:00`），Rust 只认 `Asia/Shanghai`。见 D-5 |
| `totalEntries()` 超 `i32::MAX` | `int` 静默回绕（`Integer.MAX_VALUE + 1 = -2147483648`） | `usize` + `i32::try_from` 检查 → `Err(CountOverflow)` | 有意修复，见 5.6 评价 |
| **1988 年时区历史** | **见 5.4（差 1 小时）** | | ❌ **不一致** |

### 5.2 `record` 的错误消息逐字节复核（我方独立测试，非引用 implementer）

用 `TM` op（与 `T` 相同但返回真实异常消息）跑出：

| 输入 | Rust | Java | 判定 |
|---|---|---|---|
| `TM -0.01 0` | `amount must be positive: -0.01` | `amount must be positive: -0.01` | ✅ SAME |
| `TM -0.010 0` | `amount must be positive: -0.010` | `amount must be positive: -0.010` | ✅ SAME（尾随零正确保留） |
| `TM -1.5 -5` | `amount must be positive: -1.5` | `amount must be positive: -1.5` | ✅ SAME（签名错误优先于时间戳） |
| `TM 0.00 0` | `amount must be positive: 0.00` | `amount must be positive: 0.00` | ✅ SAME |
| `TM 1 -5` | `epochMillis must not be negative` | `epochMillis must not be negative` | ✅ SAME |
| **`TM -00.50 0`** | `amount must be positive: **-00.50**` | `amount must be positive: **-0.50**` | ❌ **DIFF（D-1）** |
| **`TM -0 0`** | `amount must be positive: **-0**` | `amount must be positive: **0**` | ❌ **DIFF（D-1）** |
| **`TM -0.00 0`** | `amount must be positive: **-0.00**` | `amount must be positive: **0.00**` | ❌ **DIFF（D-1）** |
| **`TM 000.000 0`** | `amount must be positive: **000.000**` | `amount must be positive: **0.000**` | ❌ **DIFF（D-1）** |

### 5.3 `amount == null` / `balanceOf(null)` —— 明确回答

- **`amount == null`**：Rust 签名 `amount: Option<&str>`（`ledger.rs:163`），`None` → `LedgerError::NullAmount`，`Display` = `amount must not be null`（`error.rs:85`），**与 Java 逐字节一致**。但 `main.rs` 从不传 `None`，golden 也不覆盖，**该分支只由 `ledger.rs:404/451/548` 三个测试保活**。判定：✅ 已保留，但**缺一条「消息逐字节」的显式断言**——`first_error_wins_in_java_order` 用的是 `assert_eq!(..., Err(LedgerError::NullAmount))`（比较枚举），`error::tests::display_matches_java_messages` 才比较字符串。两处组合起来够用，但建议在 ledger 侧加一条 `assert_eq!(err.to_string(), "amount must not be null")`，把「结构 + 文本」钉在同一处。
- **`balanceOf(null)`**：Java 抛 `NullPointerException`（不是 IAE！消息是 `Cannot invoke "Object.hashCode()" because "key" is null`）。Rust 的 `&str` 上不可能有 null，因此**该分支类型上不可表示**——这是 Rust 的正确设计，不是缺陷。**但 README §7 的表述不准**：README 写「`balanceOf(null)` 抛 NPE → `balance_of("")` 返回 `Ok(None)`」，把「null 参数」和「空串参数」并列，容易让人误以为 Rust 的 `""` 对应 Java 的 `null`。实际上 Java 的 `balanceOf("")` **也是** `<none>`，两者本就一致；真正不可表示的是 null 本身。建议改写该行措辞。

### 5.4 【重点·务必实测】1991 年前的时区历史 —— 我实测了

用户要求「实际构造一个 1988 年的时间戳分别在 Java 和 Rust 跑」。我做了**整年 12 个月抽样 + 精确边界**，结论如下。

**Java（JDK 25.0.4.1，`tzdb` 含 `Asia/Shanghai` 的 `Shang` DST 规则）：**

```text
567993600000 => 1988-01-01 08:00:00  offset=+08:00
570672000000 => 1988-02-01 08:00:00  offset=+08:00
573177600000 => 1988-03-01 08:00:00  offset=+08:00
575856000000 => 1988-04-01 08:00:00  offset=+08:00
578000000000 => 1988-04-26 04:33:20  offset=+09:00   ← DST 已开始
578448000000 => 1988-05-01 09:00:00  offset=+09:00
581126400000 => 1988-06-01 09:00:00  offset=+09:00
583718400000 => 1988-07-01 09:00:00  offset=+09:00
586396800000 => 1988-08-01 09:00:00  offset=+09:00
589000000000 => 1988-08-31 12:06:40  offset=+09:00
589075200000 => 1988-09-01 09:00:00  offset=+09:00
591667200000 => 1988-10-01 08:00:00  offset=+08:00   ← DST 已结束
594345600000 => 1988-11-01 08:00:00  offset=+08:00
596937600000 => 1988-12-01 08:00:00  offset=+08:00
```

**Rust（`datetime.rs` 固定 +28800 秒）：**

```text
567993600000 => 1988-01-01 08:00:00
570672000000 => 1988-02-01 08:00:00
573177600000 => 1988-03-01 08:00:00
575856000000 => 1988-04-01 08:00:00
578000000000 => 1988-04-26 03:33:20   ← 与 Java 差 1 小时
578448000000 => 1988-05-01 08:00:00   ← 与 Java 差 1 小时
581126400000 => 1988-06-01 08:00:00   ← 差 1 小时
583718400000 => 1988-07-01 08:00:00   ← 差 1 小时
586396800000 => 1988-08-01 08:00:00   ← 差 1 小时
589000000000 => 1988-08-31 11:06:40   ← 与 Java 差 1 小时
589075200000 => 1988-09-01 08:00:00   ← 差 1 小时
591667200000 => 1988-10-01 08:00:00
594345600000 => 1988-11-01 08:00:00
596937600000 => 1988-12-01 08:00:00
```

**逐条差异表：**

| 时间戳（UTC ms） | Java | Rust | 差值 |
|---|---|---|---|
| 577757999000 | `1988-04-23 09:19:59` `[+09:00]` | `1988-04-23 08:19:59` | **+1h** |
| 578000000000 | `1988-04-26 04:33:20` `[+09:00]` | `1988-04-26 03:33:20` | **+1h** |
| 578448000000 | `1988-05-01 09:00:00` `[+09:00]` | `1988-05-01 08:00:00` | **+1h** |
| 589000000000 | `1988-08-31 12:06:40` `[+09:00]` | `1988-08-31 11:06:40` | **+1h** |
| 590000000000 | `1988-09-12 00:53:20` `[+08:00]` | `1988-09-12 00:53:20` | 0（DST 已结束） |
| 515548800000（1986-05-04） | `1986-05-04 09:00:00` `[+09:00]` | `1986-05-04 08:00:00` | **+1h** |
| -2208988800000（1900-01-01） | `1900-01-01 08:05:43` `[+08:05:43]` | `1900-01-01 08:00:00` | **+5m43s** |
| -649987200000（1949-05-28） | `1949-05-28 08:00:00` `[+08:00]` | `1949-05-28 08:00:00` | 0 |
| 0（1970 epoch） | `1970-01-01 08:00:00` | `1970-01-01 08:00:00` | 0 |

**结论：Rust 的 `format_time` 在 `1986-05-04 ~ 1991-09-15` 之间的 DST 窗口内与 Java 差 1 小时；在 1901 年前差 5 分 43 秒（`+08:05:43` 地方平时）。1991-09-15 之后完全一致。**

**这是真实可触发的缺陷吗？**

- **对本程序当前行为：不是**。`main.rs` 只用一个 2025 年时间戳，golden 不受影响；`record` 的 `epoch_millis` 只被存储、从不被格式化（`format_time` 是独立入口）。
- **对 API 契约：是**。`format_time(epoch_millis: i64)` 是 `pub` 方法（`ledger.rs:243`），任何调用方传入 1988 年的时间戳都会得到**错误结果**，而且是「看起来完全合理」的错误结果（差 1 小时、无告警）。
- **对文档诚信：是**。`datetime.rs:10-16` 与 README §5 的论证是「`Asia/Shanghai` 自 1991 年起不再使用 DST，全年恒为 `UTC+8`」——这个论证**只覆盖 1991 年后**，却被用来支撑「固定偏移是安全的」这个**全称**结论。README §5 后半确实承认了「不支持 1991 年之前」，但 `datetime.rs` 模块级文档用的是「这一限制是**安全**的，因为…」这种语气，**论证与结论的覆盖范围不匹配**。

**修复建议（三选一，按代价排序）**：

1. **【推荐·零代码】** 在 `datetime.rs:10-17` 与 README §5 把结论**收窄为条件式**，并加一条「会红」的测试把边界钉死：

   ```rust
   // 建议加在 datetime.rs::tests（约 261 行前）
   /// 已知限制的显式声明：1991-09-15 之前的 DST 窗口内，本实现与 Java 差 1 小时。
   /// 这条测试的作用不是「断言正确」，而是**把缺陷的存在与边界钉死**，
   /// 防止有人在不知情的情况下把这个 API 用于历史数据。
   /// Java 参照值见 report/03-verification.md §5.4。
   #[test]
   fn pre_1991_dst_window_differs_from_java_by_one_hour() {
       let zone = TimeZone::AsiaShanghai;
       // Java: 1988-05-01 09:00:00 (+09:00)；本实现：1988-05-01 08:00:00
       assert_eq!(zone.format_time(578_448_000_000), "1988-05-01 08:00:00");
       // 1991-09-15 起（DST 废止）与 Java 完全一致
       assert_eq!(zone.format_time(684_892_800_000), "1991-09-15 08:00:00");
   }
   ```

2. **【中等】** 若确实需要历史正确性：引入 `chrono` + `chrono-tz`（01-mapping §1.7 原本的方案），`TimeZone` 从枚举改为 `enum { Fixed(i32), Iana(Box<str>) }`。代价：破坏「零依赖」承诺。

3. **【务实】** 在 `format_time` 的文档里加 `# Known limitation` 段并明确「本方法只对 `epoch_millis >= 684_892_800_000`（1991-09-15）的输入与 Java 等价」。

### 5.5 `record` 对非法字面量的错误归类 —— 语义不符（D-3）

Java：`new BigDecimal("abc")` 抛 **`NumberFormatException`**（不是 `IllegalArgumentException`，虽然 NFE 是其子类，但**不被 `main` 里的 `catch (IllegalArgumentException)` 捕获**——等等，`NumberFormatException extends IllegalArgumentException`，所以**会被**捕获）。让我把这一点说清楚，因为它影响错误分类：

- `NumberFormatException extends IllegalArgumentException`，因此 Java `main` 的 `catch (IllegalArgumentException e)` **能捕获它**，会打印 `err=Character a is neither a decimal digit number...`。
- Rust：`DecimalLiteral::parse(raw).ok_or(LedgerError::AmountOverflow)?`（`ledger.rs:175`），即**非法文本与真正的数值溢出共用同一个错误变体**，消息都是 `amount is out of the supported range (fixed-point cents, i64)`。

**问题**：`amount = "abc"` 时，Rust 报的是「金额超出定点范围」——这是**误导性诊断**。一个拼写错误被诊断成数值溢出，会给排障带来真实的困扰。

**修复建议**（`rust-port/src/ledger.rs:175`，由 lead 决定是否回退）：

```rust
// 现状（第 173-175 行）：
//   解析失败在 Java 里对应 `new BigDecimal(String)` 抛 NumberFormatException，
//   属于调用方错误；这里归入 AmountOverflow（本 crate 的「金额不可用」变体）。
let literal = DecimalLiteral::parse(raw).ok_or(LedgerError::AmountOverflow)?;

// 建议：新增变体 `MalformedAmount { text: String }`，
// Display = "amount is not a valid decimal literal: {text}"（Java 无对应文本，属加固项）
let literal = DecimalLiteral::parse(raw).ok_or_else(|| LedgerError::MalformedAmount {
    text: raw.to_owned(),
})?;
```

对应 `error.rs` 需加：

```rust
/// 金额文本不是合法的十进制字面量。对应 Java `new BigDecimal(String)`
/// 抛出的 `NumberFormatException`（其 `Display` 无 golden 契约，故可自定义措辞）。
MalformedAmount {
    /// 触发本次错误的原始文本。
    text: String,
},
```

并在 `Display` 的 `match` 里加一支：`Self::MalformedAmount { text } => write!(f, "amount is not a valid decimal literal: {text}")`。

> 注意：这会**改变错误变体**，需同步更新 `ledger.rs:439` 的测试（`record("", Some("not-a-number"), -5)` 断言报 `EmptyAccountId`——该断言不受影响，因为 accountId 校验在前）。**这正是我必须指出的好消息：现有测试 `account_id_error_has_highest_priority` 里那条 `"not-a-number"` 用例证明了「解析被推迟到 accountId 之后」，所以改错误变体不会破坏校验顺序。**

### 5.6 `totalEntries` 超 `i32::MAX`：「有意修复」是否合理？—— 我的评价

**implementer 的决定**：Java `int` 累加（超 `i32::MAX` 静默回绕为负），Rust 用 `usize` + `i32::try_from` 检查，超限报 `Err(CountOverflow)`。

**我的评价：这个决定是合理的，但实现方式有一处小瑕疵，且「修复」的边界应该写得更准确。**

**合理之处**：
1. `totalEntries()` 的返回值在 golden 里只用作 `total=3` 的展示，**没有任何下游逻辑依赖它回绕**，所以修复**没有兼容成本**。
2. 静默回绕成负数是非受检错误里最恶劣的一类（不 panic、不抛异常、数据看起来「正常」），修复它符合提示词「禁用 panic 语义、用 `Result` 表达失败」的总纲。
3. 现实中要到 21.47 亿条才触发，`usize` 在 x86_64 上不可达，等于把「理论缺陷」变成「实践不可达」——这是正确的加固方向。

**瑕疵（D-2）**：`ledger.rs:258-268` 的实现是**两段检查**——先 `usize::checked_add`（防 `usize` 溢出），再 `i32::try_from(total).is_err()`（防 `i32` 溢出）。但**函数签名返回的是 `usize`**，所以第二段检查实际上是在「`usize` 装不下 `i32` 范围」时主动**降级为错误**。这在语义上是**对 Java 缺陷的「检测式复刻」**（检测到 Java 会回绕的时机就报错），而不是「扩展到 `usize`」。README §4.12 的表述是「Rust 侧返回 `usize` 并在超出 `i32` 上限时报错」——这句话对，但**「返回 `usize`」与「到 `i32::MAX` 就报错」在逻辑上是矛盾的**：既然扩到了 `usize`，为什么还在 `i32::MAX` 处设限？

**这不是 bug，但是一个未言明的设计选择**。两个自洽的选项：

- **选项 A（当前实现，建议保留但补文档）**：保留 `i32::MAX` 上限，把理由写清楚为「**刻意保持与 Java 相同的可观测边界**——超过 `i32::MAX` 时 Java 会回绕成负数（缺陷），Rust 选择报错（修复）；但两者都『在同一个点』表现出异常，便于对照排查」。这是「修复 + 保持边界一致」的折中，最合理。
- **选项 B**：去掉 `i32::try_from` 检查，真用满 `usize`，此时「修复」的语义是「彻底消除边界」。

**建议**：选 A，并把 `ledger.rs:247-257` 的文档从「返回 `usize` 并在超出 `i32` 上限时报 `CountOverflow`」改写为：

```rust
/// **与 Java 的差异（有意修复）**：Java 用 `int` 累加，超过 `Integer.MAX_VALUE`
/// 会静默回绕成负数。Rust 侧**刻意保留 `i32::MAX` 这个边界**（而不是用满 `usize`），
/// 是为了让「同一批数据在两侧都出了问题」时便于对照；但在这个边界上，
/// Rust 显式返回 `CountOverflow`，而 Java 会静默给出负数。
```

**另外，这条分支**没有任何测试**（`ledger.rs` 的 19 个测试里没有会触发 `CountOverflow` 的用例——要触发需要 21 亿条记录，物理不可行）。这是**可记录但不可测**的边界，属正常；但应在 README 的「已测/未测」清单里标注「`CountOverflow` 分支无测试，原因：需 2^31 条记录」。**当前 README §6 的「覆盖」列表给人「全测过」的印象，这不诚实。**

---

## 6. clippy 门禁的有效性评估

### 6.1 `unwrap_used = "warn"` 是否真的会拦截业务代码的 `unwrap()`？

**结论：`cargo build` 完全不拦；`cargo clippy -- -D warnings` 会拦（有效）。两者行为差异是真实的，必须靠 CI 里跑 clippy 而不是 build。**

`Cargo.toml:31-37` 配置：

```toml
[lints.clippy]
unwrap_used = "warn"
```

我在**临时副本** `verify-tmp/lintsrc/`（`robocopy` 复制，排除 `target/`）里往 `src/lib.rs` 末尾插入：

```rust
/// gate probe: business-code unwrap()
#[must_use]
pub fn gate_probe_unwrap() -> i64 {
    let v: Option<i64> = Some(1);
    v.unwrap()
}
```

**实测 1 —— `cargo build`（不带 `-D warnings`）：**

```text
   Compiling account-ledger v0.1.0 (...\verify-tmp\lintsrc)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.99s
build exit=0            ← 完全放行，连警告都没有
```

> 为什么连警告都没有：`[lints.clippy]` 里的 lint **只在 `cargo clippy` 运行时生效**；`cargo build` 用 rustc，不加载 clippy 的 lint 集合。而 `[lints.rust]` 里的 `unsafe_code = "forbid"` 是 rustc lint，所以 build 也拦得住（这是两者的关键区别）。

**实测 2 —— `cargo clippy --all-targets -- -D warnings`：**

```text
error: used `unwrap()` on `Some` value
  --> src\lib.rs:65:5
   |
65 |     v.unwrap()
   |     ^^^^^^^^^^
   = note: `-D clippy::unnecessary-literal-unwrap` implied by `-D warnings`

error: used `unwrap()` on an `Option` value
  --> src\lib.rs:65:5
   |
65 |     v.unwrap()
   |     ^^^^^^^^^^
   = note: if this value is `None`, it will panic
   = help: consider using `expect()` to provide a better panic message
   = note: `-D clippy::unwrap-used` implied by `-D warnings`

error: could not compile `account-ledger` (lib) due to 2 previous errors
clippy exit=101
```

**结论：门禁有效，不是形同虚设。** 而且 `unwrap_used = "warn"` 与 `-D warnings` 的组合确实奏效（`-D clippy::unwrap-used implied by -D warnings` 这行就是证据）。

### 6.2 `expect_used` 缺口 —— **这是真缺口（D-8）**

`Cargo.toml:35-37` 的注释解释了为什么不设 `expect_used`：

```toml
# 说明：故意不把 expect_used 设为 warn，否则 `cargo clippy --all-targets -- -D warnings`
# 会连测试里的 expect("...") 一起拒绝，与「测试中请用 expect 并带说明文字」的要求冲突。
```

**这个理由是对的**（`--all-targets` 确实会把 `#[cfg(test)]` 也算进去），但它导致了一个**真实的门禁缺口**：**业务代码里的 `expect()` 完全不被拦截。**

**实测**（`verify-tmp/lintsrc3/`，把 `expect` 的参数设为函数入参，避免被 `unnecessary_literal_unwrap` 顺带抓到）：

```rust
/// gate probe: 业务代码里的 expect()，值来自外部（不会触发 literal_unwrap）
pub fn gate_probe_expect(v: Option<i64>) -> i64 {
    v.expect("business code expect probe")
}
```

```text
=== clippy (expect 来自参数，仅 expect_used 可拦) ===
    Checking account-ledger v0.1.0 (...\verify-tmp\lintsrc3)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.55s
clippy exit=0            ← 完全放行
```

**对比**：第一个探针（`Some(1).unwrap()`）之所以被拦，其实**主要功劳是 `unnecessary_literal_unwrap`**（那条 help 明确给出 `#unnecessary_literal_unwrap`）。也就是说：**如果 `unwrap()` 作用在运行期才确定的值上（真实场景基本都是如此），是否有 `unwrap_used` 才是关键**——而 `expect` 连这条兜底都没有。

**风险具体在哪**：README §6 第 253 行写「`expect` 仅在业务代码之外使用」，`lib.rs:38` 写「**无 `unwrap()`**：业务代码与测试均使用 `?` / `expect("说明")`」——但 `lib.rs:38` 这句话本身就把 `expect` 描述成业务代码的合法写法！**这是一个自相矛盾的纪律声明**：`lib.rs` 说业务代码可以用 `expect`，README 说不行，而门禁两处都不管。

**修复建议**（`rust-port/Cargo.toml`，推荐方案，语义精确）：

```toml
[lints.clippy]
unwrap_used = "warn"
# 业务代码同样禁止 expect()（README §6 与黄金纪律要求「src/ 零 unwrap 零 expect」）。
# 与 --all-targets 的冲突在 src/lib.rs 顶层用 cfg_attr 局部豁免测试编译：
expect_used = "warn"
```

并在 `rust-port/src/lib.rs:45-46` 附近加：

```rust
// 测试编译（cargo test / clippy --all-targets 的 #[cfg(test)] 部分）豁免 expect_used，
// 因为提示词明确允许测试用 expect("说明") 而不是 unwrap()。
// 集成测试（tests/golden.rs）是独立 crate 根，需要单独的 #![allow]，见该文件首行。
#![cfg_attr(test, allow(clippy::expect_used))]
```

> **验证方法（给 lead 的复现步骤）**：改完后在 `src/` 某个非 `#[cfg(test)]` 函数里插一个 `v.expect("x")`（`v` 来自入参），跑 `cargo clippy --all-targets -- -D warnings`，应当 **exit 101** 且点名 `expect-used`；同时 `cargo test` 仍应 51 passed（证明测试里的 `expect` 没被误伤）。
>
> ⚠️ 注意：`tests/golden.rs` 是**独立 crate**，`#![cfg_attr(test, ...)]` 在它里面 `test` 不成立，需要在该文件首行加 `#![allow(clippy::expect_used)]`。这一点 implementer 必须同时处理，否则一开启 `expect_used` 就会把 golden.rs 的 12 处 `expect(` 全部打红。

### 6.3 额外发现：`clippy::panic` / `indexing_slicing` 也没开

01-mapping §4.3 建议：

> 「在 `src/lib.rs` 顶部加 `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing))]`」

实际 `lib.rs:45-46` 只有：

```rust
#![deny(missing_docs)]
#![forbid(unsafe_code)]
```

`panic!` 与 `indexing_slicing` **都没有启用**。当前代码确实没有 `panic!`、也没有裸索引（`money.rs` 用 `get()`），所以**没有现存违规**；但缺少门禁意味着**未来**有人写 `v[0]` 或 `panic!()` 不会被拦。属**加固缺口（D-9）**，优先级低于 `expect_used`。

> 补充：`missing_debug_implementations = "warn"` 与 `unsafe_code = "forbid"` 在 `[lints.rust]`，**这两条 `cargo build` 就会生效**，因为它们是 rustc lint。这是与 clippy lint 的关键区别，配置时要想清楚哪些「必须 build 就拦」。

---

## 7. 校验计划（CI 可执行版）

### 7.1 本地 pwsh 脚本（可直接落地）

放到 `rust-port/ci.ps1`。**注意所有 stdout 捕获必须走原始字节**，否则会遇到我在 1.4 节踩过的 UTF-16 坑。

```powershell
#Requires -Version 7
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$fail = 0

function Step($name, [scriptblock]$body) {
    Write-Host "`n=== $name ===" -ForegroundColor Cyan
    & $body
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $name (exit $LASTEXITCODE)" -ForegroundColor Red
        $script:fail++
    } else {
        Write-Host "OK: $name" -ForegroundColor Green
    }
}

Push-Location $root
try {
    # 1. 构建（rustc lint：unsafe_code=forbid 在此生效）
    Step 'cargo build' { cargo build --offline }

    # 2. 测试（51 项；含 golden 集成测试）
    Step 'cargo test' { cargo test --offline }

    # 3. clippy 门禁（clippy lint：unwrap_used / expect_used 在此生效，-D warnings 升级为错误）
    Step 'cargo clippy' { cargo clippy --all-targets --offline -- -D warnings }

    # 4. golden 逐字节比对（原始字节，避免 PowerShell 的 UTF-16 重定向陷阱）
    Step 'golden byte-for-byte' {
        $psi = [Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = Join-Path $root 'target\debug\account-ledger.exe'
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError  = $true
        $psi.UseShellExecute = $false
        $p = [Diagnostics.Process]::Start($psi)
        $ms = [IO.MemoryStream]::new()
        $p.StandardOutput.BaseStream.CopyTo($ms)
        $err = $p.StandardError.ReadToEnd()
        $p.WaitForExit()

        if ($p.ExitCode -ne 0) { Write-Host "binary exit $($p.ExitCode): $err"; $global:LASTEXITCODE = 1; return }
        if ($err) { Write-Host "unexpected stderr: $err"; $global:LASTEXITCODE = 1; return }

        $actual = $ms.ToArray()
        $goldenPath = Join-Path $root '..\java-in\golden.txt'
        $golden = [IO.File]::ReadAllBytes((Resolve-Path $goldenPath))

        if ($actual.Length -ne $golden.Length) {
            Write-Host "size mismatch: rust=$($actual.Length) golden=$($golden.Length)"
            $global:LASTEXITCODE = 1; return
        }
        for ($i = 0; $i -lt $golden.Length; $i++) {
            if ($actual[$i] -ne $golden[$i]) {
                Write-Host "first diff at byte $i : rust=$($actual[$i]) golden=$($golden[$i])"
                $global:LASTEXITCODE = 1; return
            }
        }
        Write-Host "identical: $($golden.Length) bytes"
        $global:LASTEXITCODE = 0
    }

    # 5. golden 新鲜度：java-in/AccountLedger.java 若比 golden.txt 新，说明 golden 可能过期
    Step 'golden freshness' {
        $java  = Get-Item (Join-Path $root '..\java-in\AccountLedger.java')
        $gold  = Get-Item (Join-Path $root '..\java-in\golden.txt')
        if ($java.LastWriteTime -gt $gold.LastWriteTime) {
            Write-Host "STALE: AccountLedger.java is newer than golden.txt — regenerate golden!"
            $global:LASTEXITCODE = 1; return
        }
        Write-Host "golden is newer than source"
        $global:LASTEXITCODE = 0
    }
} finally {
    Pop-Location
}

if ($fail -gt 0) { Write-Host "`n$fail step(s) failed" -ForegroundColor Red; exit 1 }
Write-Host "`nall gates passed" -ForegroundColor Green
```

### 7.2 GitHub Actions 草案

```yaml
name: verify
on: [push, pull_request]

jobs:
  rust-gates:
    runs-on: ubuntu-latest
    defaults: { run: { working-directory: rust-port } }
    steps:
      - uses: actions/checkout@v4

      - uses: dtolnay/rust-toolchain@stable
        with:
          components: clippy

      - name: build
        run: cargo build --offline

      - name: test
        run: cargo test --offline

      # 关键：clippy 才是 lint 门禁，build 不会加载 [lints.clippy]
      - name: clippy (deny warnings)
        run: cargo clippy --all-targets --offline -- -D warnings

      - name: golden byte-for-byte
        run: |
          ./target/debug/account-ledger > /tmp/actual.txt
          cmp /tmp/actual.txt ../java-in/golden.txt \
            || { echo "::error::stdout differs from golden"; diff -u ../java-in/golden.txt /tmp/actual.txt; exit 1; }

  # ---- 「golden 与 Java 源同步」的守卫：确保 golden 真的是 Java 跑出来的 ----
  golden-sync:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-java@v4
        with: { distribution: temurin, java-version: '21' }

      - name: recompile & rerun the Java reference
        run: |
          cd java-in
          javac -d out AccountLedger.java
          java -cp out AccountLedger > /tmp/java-golden.txt

      - name: golden must equal fresh Java output
        run: |
          if ! cmp -s /tmp/java-golden.txt java-in/golden.txt; then
            echo "::error::java-in/golden.txt is stale — Java source changed but golden was not regenerated."
            diff -u java-in/golden.txt /tmp/java-golden.txt
            exit 1
          fi
          echo "golden is in sync with AccountLedger.java"
```

**这个 `golden-sync` job 是对「如何避免 Java 侧改动后 golden 未更新」的直接回答**：不信任仓库里的 `golden.txt`，**每次 CI 都重新编译并运行 Java**，再与仓库里的 golden 比对。任何人改了 `AccountLedger.java` 而忘了更新 golden，CI 立刻红。

> 本地版更简单：`pwsh -File rust-port/ci.ps1`（第 5 步的 freshness 检查）+ 一条 `java -cp java-in/out AccountLedger | diff - java-in/golden.txt`。

### 7.3 「Rust Anything 式」行为录制方案的落地建议

「行为录制」的核心思路是：**把 Java 侧当作 oracle，把输入/输出对存成数据文件，Rust 侧回放并逐条比对**。我这次做的差分驱动其实就是它的手工雏形。建议这样落地：

**（1）目录结构**

```text
behavior/
├── cases/                     # 录制得到的输入/输出对
│   ├── money.jsonl            # {"op":"quantize","in":"10.005","out":1001}
│   ├── ledger.jsonl           # {"op":"record","id":"A","amount":"0.001","ms":0,"out":{"seq":1}}
│   └── time.jsonl             # {"op":"format","ms":1735660800000,"out":"2025-01-01 00:00:00"}
└── Record.java                # 用 Java 侧生成这些 jsonl（编译 java-in/AccountLedger.java）
```

**（2）录制端（Java）**

- 每个行为点（量化、signum、plainString、record、balance、formatTime、totalEntries）都写一个**独立可复现的入口**，把 `输入 → 输出` 追加到 `jsonl`；
- **输入集必须是「生成器 + 种子」可复现的**，而不是随机后不管。例如：`穷举 0..30 × .000-.999`（正是我这次用 62,000 条得出的结论：穷举比分位数随机更有效）；
- 输出必须是**精确字符串**（不是 `double`），否则录制本身就引入了精度损失。

**（3）回放端（Rust）**

- 一个 `tests/behavior.rs`，`include_str!` 读 jsonl，逐条断言；
- **失败信息必须给出 `输入 / 期望 / 实际` 三行**，否则数据驱动测试的排障成本会失控；
- 回放测试应被 CI 当作**一等公民**（与 golden 同级），而不是「额外加分项」。

**（4）这次审查已经证明的三件事，直接决定方案的优先级：**

| 行为区 | 是否需要录制 | 理由（本次实测证据） |
|---|---|---|
| **金额量化** | **可以降低优先级** | 已用 62,095 条穷举证明等价（第 3.3 节）。真正需要的是**守住**这个等价性（防止回归），所以录制值应作为**回归基线**而非「发现器」 |
| **错误消息文本** | **最高优先级** | 本次 4 个真实差异（D-1）**全部**出现在这一区。而 golden 只覆盖 3 条消息，覆盖率约 3/8。**这是录制收益最大的地方** |
| **时间格式化** | **高优先级** | 1991 年前的 DST（D-10）在 golden 里完全不可见；一旦录制 1986–1991 的抽样点，差异会立刻显形 |
| `balanceOf` 三态 | 中 | 空桶不可构造（2.3 节已论证），录制价值有限 |
| 并发行为 | **不适合录制** | 并发不可确定性回放；应改用第 4.3 节的**确定性不变量测试** + 变异测试 |

**（5）建议的门禁组合（按性价比排序）**

1. `clippy --all-targets -- -D warnings`（**必须有**，且必须补 `expect_used`）；
2. `cargo test`（51 项，已有效）；
3. golden 逐字节（必须有，但**要修 README 的 205→206**）；
4. `golden-sync` job（必须有，解决 golden 过期）；
5. **错误消息录制分支**（性价比最高，本次 4 个真实缺陷都在这里）；
6. 时间格式化边界录制（覆盖 1991 前）；
7. 变异测试（针对第 4.3 节三个存活的变异，作为**测试自身的质量门禁**，不必进主 CI，可每周跑）。

---

## 8. 缺陷清单（按严重度排序）

### 严重（建议回退给 implementer）

#### D-1 ⛔ `toPlainString()` 未归一化「前导零」与「负零」→ 错误消息与 Java 不一致（**真实可达**）

- **现象**：Java 的 `BigDecimal.toPlainString()` 会**裁掉整数部分的前导零**、并把**负零的负号去掉**；Rust 的 `DecimalLiteral::plain` 原样保留了输入形态。
- **实测（同一批输入并排）**：

  | 输入 | Rust `plain_string()` / 错误消息 | Java `toPlainString()` / 错误消息 |
  |---|---|---|
  | `000.005` | `000.005` | `0.005` |
  | `0007.005` | `0007.005` | `7.005` |
  | `000.000` | `000.000` | `0.000` |
  | `-0` | `-0` | `0` |
  | `-0.00` | `-0.00` | `0.00` |
  | `-0.0` | `-0.0` | `0.0` |
  | `-00.50` | `-00.50` | `-0.50` |
  | `+000.5` | `000.5` | `0.5` |

  Java 侧探针输出（`verify-tmp/java/PlainProbe.java`）：
  ```text
  000.005 => plain=0.005 | signum=1 | scale=3
  0007.005 => plain=7.005 | signum=1 | scale=3
  000.000 => plain=0.000 | signum=0 | scale=3
  -0 => plain=0 | signum=0 | scale=0
  -0.00 => plain=0.00 | signum=0 | scale=2
  -00.50 => plain=-0.50 | signum=-1 | scale=2
  ```

- **用户可见后果**：`record("A", Some("-0"), 0)` 在 Java 打印 `amount must be positive: 0`，在 Rust 打印 `amount must be positive: -0`；`record("A", Some("-00.50"), 0)` 在 Java 是 `-0.50`，Rust 是 `-00.50`。**这是错误消息文本契约的破坏**，而错误消息正是 01-mapping §2.1 第 1 条列的「兼容契约」。
- **根因定位**：
  - `rust-port/src/money.rs:293-306`（`expand_plain` 的输出拼接）：`(integer_digits, fraction_digits)` 分支里 `out.push_str(&integer_digits)` **没有裁前导零**；
  - `rust-port/src/money.rs:294-296`：`if sign < 0 { out.push('-') }` **在 `is_zero()` 时也应跳过**；
  - 具体地，`money.rs:266-276` 的 `int_len >= digit_count` 分支直接把 `digits`（含前导零）右侧补零，`money.rs:277-280` 的常规分支按 `int_len` 切分，两处都保留了输入原文的前导零。
- **修复建议（`rust-port/src/money.rs`，`expand_plain`）**：

  ```rust
  // 在 expand_plain 里，把整数部分的前导零裁掉（但至少保留一位）。
  // BigDecimal("000.005").toPlainString() == "0.005"，BigDecimal("0123") == "123"。
  let integer_digits_trimmed: String = {
      let t = integer_digits.trim_start_matches('0');
      if t.is_empty() { "0".to_owned() } else { t.to_owned() }
  };

  // 负号只在「非零」时输出：BigDecimal("-0.00").toPlainString() == "0.00"
  let negative = sign < 0 && !all_zero;
  if negative {
      out.push('-');
  }
  out.push_str(&integer_digits_trimmed);
  ```

  其中 `all_zero` 用现成的 `digits.bytes().all(|b| b == b'0')` 计算（等价于 `DecimalLiteral::is_zero`，但 `expand_plain` 是自由函数，需要把 `digits` 传进去或在此处重算）。
- **配套测试建议**（加在 `money.rs::tests::plain_string_keeps_authored_shape` 之后）：

  ```rust
  /// BigDecimal.toPlainString() 会归一化：前导零被裁掉、负零去掉负号。
  /// 参照 JDK 实测（见 report/03-verification.md §8 D-1）。
  #[test]
  fn plain_string_removes_leading_zeros_and_negative_zero() {
      assert_eq!(lit("000.005").plain_string(), "0.005");
      assert_eq!(lit("0007.005").plain_string(), "7.005");
      assert_eq!(lit("000.000").plain_string(), "0.000");
      assert_eq!(lit("0123").plain_string(), "123");
      assert_eq!(lit("000000").plain_string(), "0");
      assert_eq!(lit("-0").plain_string(), "0");
      assert_eq!(lit("-0.00").plain_string(), "0.00");
      assert_eq!(lit("-00.50").plain_string(), "-0.50");
      assert_eq!(lit("+000.5").plain_string(), "0.5");
      // 已正确的形状不能被破坏
      assert_eq!(lit("-0.01").plain_string(), "-0.01");
      assert_eq!(lit("7.50").plain_string(), "7.50");
      assert_eq!(lit("1.2300").plain_string(), "1.2300");
  }
  ```

  并注意 `ledger.rs:536-540`（`zero_amount_is_rejected`）里有 `formatted: "-0.00".to_owned()` 的断言，**修 D-1 后必须改为 `"0.00"`**（否则该测试会红——这正好证明修复生效）。

- **严重度理由**：这是**唯一一条会让「错误消息」与 Java 不一致的缺陷**，而错误消息是 golden 之外的显式兼容契约（01-mapping §2.1）。且修复成本极低（约 6 行 + 1 个测试）。

#### D-2 ⚠️ 1986–1991 年 `Asia/Shanghai` DST 缺失（**实测差 1 小时**）

- 详见 5.4。**不修代码的话，至少必须收窄文档声明 + 加一条「把差异钉死」的测试**，否则这是「已知缺陷但没有任何护栏」。
- 严重度：对本程序 golden 无影响，对 `pub fn format_time` 的 API 契约有影响。**故列「严重」是为了文档诚信，而非 golden 风险。**

#### D-3 ⚠️ 非法金额文本被归类为 `AmountOverflow`（**误导性诊断**）

- 详见 5.5。`record("A", Some("abc"), 0)` → `amount is out of the supported range (fixed-point cents, i64)`，而 Java 是 `NumberFormatException`。
- 修复建议已给出（新增 `MalformedAmount` 变体）。
- 严重度：不破坏 golden，但**诊断质量差**，且 01-mapping §2.2 的错误表里**根本没有「非法字面量」这一行**——说明 Step 1 遗漏了这个分支，Step 2 用一个不合适的变体凑上了。

### 中等

#### D-4 ⚠️ 并发原语偏离 01-mapping 决策：`Mutex` → `RwLock`

- `ledger.rs:98` 是 `RwLock`，01-mapping §1.4/§5.3 明确决策 `Mutex`。实现的文档理由（「读多写少」）与 01-mapping 的理由（「读写同频，收益为负」）**互相矛盾**。
- **语义影响判定：可接受**（4.2 节论证：Java 的读路径本来就没有 `synchronized`，`RwLock` 只会更强）。
- **但**：README §4.11 与实际一致（都写 `RwLock`），所以**只有 01-mapping 与实际实现不一致**。建议 lead 决定：要么在 01-mapping 里补一条「Step 2 实施时改为 RwLock，理由：…」的决策变更记录，要么让 implementer 改回 `Mutex`。**不允许两者并存而不作说明**——这正是这类重构流水线最该避免的「决策漂移」。

#### D-5 ⚠️ `TimeZone` 收窄为单枚举，`ZoneId` 的「任意时区」契约丢失

- Java `ZoneId` 支持任意 IANA + `UTC` + 偏移；Rust `TimeZone` 只有 `AsiaShanghai`（`datetime.rs:35-38`）。
- 01-mapping 表格 #13 原本计划「`Box<str>` 保原文 + `chrono_tz::Tz` 解析结果」，实现改成了枚举白名单。
- **对 golden 等价**，但 `TimeZone::parse("UTC")` 返回 `None`，而 Java `ZoneId.of("UTC")` 成功。这是**已收窄的 API**，属既定取舍（零依赖的必然代价），但应在 README §7 明确列出「`UTC`/`+08:00` 等合法 ZoneId 也被拒绝」这一具体表现，而不只是笼统写「仅固定 UTC+8」。

#### D-6 ⚠️ 两个并发测试对本程序最关键的不变量**零捕获力**（变异测试证明）

- 详见 4.3（变异 A/B/D 全部 SURVIVED，D 连跑 5 次 0 捕获）。
- 修复建议已给出（`sequence_order_matches_insertion_order_per_account`）。

#### D-7 ⚠️ 文档与代码不一致（4 处小错）

| 位置 | 文档写的 | 实际 | 建议 |
|---|---|---|---|
| `rust-port/README.md:278` | 「逐字节一致（**205 字节**）」 | **206 字节** | 改为 206 |
| `rust-port/src/error.rs:36` | 「Rust 用 **`Option<Money>`** 表达，`None` 即触发此错误」 | 签名是 `Option<&str>`（`ledger.rs:163`） | 改为 `Option<&str>` |
| `rust-port/src/lib.rs:38` | 「**无 `unwrap()`**：业务代码与测试均使用 `?` / **`expect("说明")`**」 | 与 README §6:253「`expect` 仅在业务代码之外使用」矛盾 | 统一措辞：「业务代码零 `unwrap`/`expect`；测试零 `unwrap`、允许带说明的 `expect`」 |
| `rust-port/README.md:266` | 「`balanceOf(null)` 抛 NPE → `balance_of("")` 返回 `Ok(None)`」 | 把「null」与「空串」并列，易被误读为二者等价（实际 Java 的 `balanceOf("")` 也是 `<none>`） | 改写为「Rust 无 null，该分支类型上不可表示；`""` 在两侧都返回 `<none>`」 |

#### D-8 ⚠️ `expect_used` 门禁缺口（**实测 exit 0**）

- 详见 6.2。业务代码里的 `expect()` 完全绕过 `clippy --all-targets -- -D warnings`。
- 修复建议已给出（`Cargo.toml` 加 `expect_used = "warn"` + `lib.rs` 的 `cfg_attr(test, allow(...))` + `tests/golden.rs` 首行 `#![allow(clippy::expect_used)]`）。

### 轻微

#### D-9 `clippy::panic` / `clippy::indexing_slicing` 未启用

- 01-mapping §4.3 建议启用，实际没有（`lib.rs:45-46` 只有 `missing_docs` + `forbid(unsafe_code)`）。当前无违规，属未来防护缺口。

#### D-10 i64 定点 vs BigDecimal 任意精度的边界连坐（**已记录，判定可接受**）

- `|amount| > 9.223e16 元` 时 Rust 报 `AmountOverflow` / `BalanceOverflow`，Java 照常计算。差分测试里体现为 8 条连坐（`T 1e18`、`T 999999999999999999`、`B ACC`、`N` 等）。
- 01-mapping §1.1 已显式承认。**判定：可接受**（这是选 `i64` 定点的已知代价，且 01-mapping 给了容量复核）。
- 唯一建议：README §8 的「验收结果」应补一行「已知非等价输入域：`|amount| > 92233720368547758.07 元`」，让验收结论的适用范围完整。

#### D-11 `CountOverflow` 分支无测试（**物理不可测**，但需声明）

- 详见 5.6 末。需 21 亿条记录才能触发，不可测是合理的；但 README §6 的覆盖清单应显式标注「此分支未测」。

---

## 9. 复验记录与可复现性

### 9.1 我做过的事（按时间顺序）

1. 读完全部 6 个源文件 + `tests/golden.rs` + `README.md` + `01-mapping.md` + `java-in/AccountLedger.java`；
2. `cargo clean` → `cargo build` → `cargo test` → `cargo clippy --all-targets -- -D warnings` → 原始字节比对 golden；
3. 建 Java 驱动器（`FuzzDriver.java`）+ Rust 驱动器（独立 crate `verify-tmp/fuzz-harness`，path 依赖）；
4. 生成 62,329 条语料（含 62,000 条穷举），双向差分，逐行比对；
5. 定向探针：`PlainProbe.java`（toPlainString 归一化）、`TzProbe.java` + `tzprobe.rs`（时区历史）、`edgeprobe.rs`（溢出边界）；
6. 变异测试 3 轮（A/B/D），每次跑完立即还原；
7. clippy 门禁 3 次注入（`unwrap` 探针 / `expect` 字面量探针 / `expect` 入参探针）；
8. 清理全部临时产物，复核 `rust-port` 与 `java-in` 未被改动，重跑四条门禁确认仍全绿。

### 9.2 保留的可复现脚本（`verify-tmp/`，共 14 个文件）

| 文件 | 用途 |
|---|---|
| `gen_corpus.py` | 生成 62,329 条语料到 `in-big.txt` |
| `diff_run.py` | 同一 stdin 喂 Java + Rust，逐行比对，按 op 聚合差异 |
| `mutate.py` | 变异 A（sequence 去 checked）+ 变异 B（拆临界区），含自动还原 |
| `mutate_d.py` | 变异 D（拆临界区 + `yield_now`，跑 5 次统计捕获率） |
| `java/FuzzDriver.java` | Java 差分驱动器（op: Q/S/P/T/TM/B/E/N/F/R） |
| `java/PlainProbe.java` | `toPlainString` 归一化探针（D-1 证据） |
| `java/TzProbe.java` | 时区历史探针（D-2 证据） |
| `java/DstEdge.java`、`java/DstEdge2.java` | 1988 DST 精确边界探针 |
| `fuzz-harness/{Cargo.toml,Cargo.lock,src/main.rs}` | Rust 差分驱动器 |
| `fuzz-harness/src/bin/{tzprobe.rs,edgeprobe.rs}` | Rust 侧时区 / 溢出探针 |

**复现方式**：

```powershell
# Java 侧
cd verify-tmp\java
javac -d cls ..\..\java-in\AccountLedger.java FuzzDriver.java PlainProbe.java TzProbe.java
# Rust 侧
cd ..\fuzz-harness
cargo build --offline --bins
# 差分
cd ..
& $py gen_corpus.py
& $py diff_run.py
# 变异（会临时复制 rust-port，跑完自动还原）
& $py mutate.py
& $py mutate_d.py
```

### 9.3 清理与洁净性确认

- 已删除：`verify-tmp/{mutsrc, lintsrc, lintsrc2, lintsrc3}`（变异/门禁注入副本，共 4 个完整 crate 副本）、`verify-tmp/**/target`（28.9 MB 构建产物）、`verify-tmp/java/cls`（编译输出）、全部中间 `.txt` 语料与输出；
- `rust-port/src/`、`rust-port/tests/`、`java-in/`、`report/01-mapping.md` 的 `LastWriteTime` 全部早于本次会话开始时间，**未被触碰**；
- `java-in/golden.txt` 的 SHA256 仍为 `A95C51679B3CE8C344229631327C22F23F69345ADBA846FAC2FF3722EF770A82`（与第 1.4 节一致，未被改写）；
- 清理后重跑：`cargo build` exit 0、`cargo test` **51 passed / 0 failed**、`cargo clippy --all-targets -- -D warnings` exit 0、二进制仍输出 11 行 —— **被测工程状态与审查前完全一致**。

---

## 10. 给 lead 的裁决建议

**放行判定：有条件放行（conditional pass）。**

**理由**：三条核心门禁与 golden 字节契约**真实成立**，而且我用 62,095 条穷举级差分**独立证明**了最危险的 HALF_UP 等价性。这个实现的质量高于我的基线预期——特别是 `sub_cent_amount_is_accepted_and_quantized_to_zero`、`account_id_error_has_highest_priority`（含 `"not-a-number"` 那条）、`round_then_sum_differs_from_sum_then_round` 这三条测试，都是**有真实区分力**的，不是凑数。

**但我建议把以下 3 项回退给 implementer**（按性价比）：

| 优先级 | 缺陷 | 工作量 | 为什么值得做 |
|---|---|---|---|
| P0 | **D-1** 前导零/负零归一化 | ~6 行 + 1 个测试 | 唯一一条让**错误消息**与 Java 不一致的缺陷，而错误消息是显式兼容契约 |
| P1 | **D-8** `expect_used` 门禁缺口 | 3 行配置 + 1 行 allow | 门禁当前对 `expect` 完全失效，而纪律文档自相矛盾（D-7 第 3 行） |
| P1 | **D-2** 1991 前时区 | 文档 + 1 个测试（零代码） | 不修代码也必须加护栏，否则「已知缺陷无测试」 |
| P2 | **D-6** 并发测试零捕获力 | 1 个新测试 | 变异测试已证明现有断言全是可交换量，抓不到真实竞态 |

**不建议回退**：D-4（`RwLock`，语义可接受，只需在 01-mapping 补变更记录）、D-10（i64 边界，已记录且是既定取舍）、D-11（物理不可测）。

**最后一句对抗性提醒**：这次审查里，**48 条差分差异中有 40 条是噪音**（驱动器编码差异 + 已知的 i64 边界连坐），真正的实现缺陷只有 6 条（`P` 的前导零/负零），而它们**全部集中在同一个函数 `expand_plain` 里**。这提示一个规律：**金额的数值语义已经被穷举证明是对的，但「把一个数渲染成 Java 眼中的那个字符串」这类**文本归一化**语义，仍然是重构里最容易漏的一层**。建议把这一条写进流水线的 Step 1 检查清单：**「凡 Java 用 `toString`/`toPlainString`/`format` 产出文本的地方，必须先单独测量该方法的归一化规则（前导零、负零、尾随零、指数展开），不能假设『原样保留输入』就是等价」。**
