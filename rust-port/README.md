# account-ledger — Java's `AccountLedger`, ported to Rust

**English** | [简体中文](README.zh-CN.md)

**Caffeine-free Java.**

Java is coffee. Decaf is coffee with the defining ingredient removed: same flavour, no runtime. That is the premise of this crate, and the reason it ships in [`leiming2333/decaf`](https://github.com/leiming2333/decaf).

This is the output of **Step 2 (implementation)** in a Java → Rust structured refactor pipeline:

| | |
|---|---|
| **Input** | [`../java-in/AccountLedger.java`](../java-in/AccountLedger.java) — 135 lines |
| **Acceptance bar** | `cargo run` stdout must match the Java program's real output **byte for byte** |
| **Dependencies** | **none** — std only, zero third-party crates |
| **Verification** | 56 tests, clippy clean under `-D warnings`, 206-byte golden match |

This is not a line-by-line translation. Java gets its behaviour from `BigDecimal`, `ZoneId`, `DateTimeFormatter` and `synchronized`; this crate rebuilds each of those guarantees explicitly, documents the contract, and states plainly where it stops matching Java (§6, §8, §9).

---

## 1. Quick start

```powershell
cd rust-port

cargo build                                      # compile
cargo test                                       # all 56 tests
cargo clippy --all-targets -- -D warnings        # gate: zero warnings
cargo run                                        # print the golden output
```

| Command | What it proves |
|---|---|
| `cargo build` | Compiles clean, no warnings |
| `cargo test` | 56 tests pass (lib 47 + bin 3 + golden 5 + doctest 1) |
| `cargo clippy --all-targets -- -D warnings` | Zero lints, including the `unwrap_used` / `expect_used` gates |
| `cargo run` | Stdout equals the golden file, byte for byte |

Add `--offline` in this environment (`cargo build --offline`, `cargo test --offline`, …). The machine cannot reach crates.io over HTTPS, and the crate downloads nothing anyway.

---

## 2. Demo output

`cargo run` writes **11 lines / 206 bytes**, LF only, with a trailing newline. This is the golden baseline:

```text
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
```

Every line is a contract, not a sample. Read them against §5: `7.50` proves fixed two-decimal rendering, `balanceZ=<none>` proves the three-state balance, `err2` proves the error carries the original text.

---

## 3. Dependencies

**None.** `[dependencies]` in `Cargo.toml` is empty.

This is a verified decision, not laziness:

| Common choice | Why it is not here |
|---|---|
| `thiserror` | Only saves the boilerplate of a hand-written `Display` + `std::error::Error`. This crate has one error enum with nine variants; the hand-written version (`src/error.rs`) is equivalent, and since the message text is a byte-level contract with the golden file, owning it is the safer option. |
| `chrono` / `chrono-tz` | They exist to render one `yyyy-MM-dd HH:mm:ss` string at a fixed `+08:00` offset. Pulling in a whole tzdata is not worth it. See §6. |
| `rust_decimal` | The money requirements are "two decimals, HALF_UP, add them up". `i64` cents does exactly that with fully deterministic behaviour. See §5.1. |

---

## 4. Module layout

```text
rust-port/
├── Cargo.toml          # package config + [lints] table (unsafe_code=forbid, unwrap_used=warn)
├── README.md
├── README.zh-CN.md     # Chinese original, archived
├── src/
│   ├── lib.rs          # library root: module wiring, docs, re-exports, crate invariants
│   ├── error.rs        # LedgerError enum + hand-written Display / std::error::Error
│   ├── money.rs        # DecimalLiteral (decimal parsing) + Money (i64 cents) + HALF_UP
│   ├── datetime.rs     # TimeZone (fixed UTC+8) + civil-date conversion + formatting
│   ├── ledger.rs       # Entry / Ledger / internal state and concurrency control
│   └── main.rs         # demo entry point: 11 println! lines, one per Java statement
└── tests/
    └── golden.rs       # end-to-end: runs the real binary, compares stdout byte for byte
```

| Module | Responsibility | Java counterpart |
|---|---|---|
| `error` | Concrete `LedgerError` enum; `Display` text **is** the golden contract | `IllegalArgumentException` |
| `money` | Decimal literal parsing, HALF_UP rounding, `i64`-cent amounts | `BigDecimal` + `RoundingMode.HALF_UP` |
| `datetime` | Fixed `UTC+8` offset, `civil_from_days` Gregorian conversion, formatting | `ZoneId.of("Asia/Shanghai")` + `DateTimeFormatter` |
| `ledger` | `Entry`, `Ledger` (`RwLock<LedgerState>`), validation, concurrency | the `AccountLedger` class |
| `main` | Sequences the 11 output lines | `main(String[])` |

Four crate-level invariants (`src/lib.rs`):

1. **No floating point.** The crate contains no `f32`/`f64` arithmetic; money is `i64` cents end to end.
2. **No `unwrap()` / `expect()` in production code.** Failures travel as `?` and `Result`.
3. **No `unsafe`.** Enforced by `[lints.rust] unsafe_code = "forbid"`.
4. **Thread-safe.** `Ledger` is `Send + Sync`; share it as `Arc<Ledger>`.

---

## 5. Key semantic decisions

Each item below is a place where the obvious port would break the golden file or the semantics. They are ordered roughly by how easy they are to get wrong.

### 5.1 Money is `i64` cents rounded with decimal HALF_UP — never `f64`

Java's `BigDecimal` is an **exact decimal** value. `f64` cannot carry it, and the difference is observable:

| Input | Java `setScale(2, HALF_UP)` | With `f64` |
|---|---|---|
| `10.005` | `10.01` | `10.004999…` → `10.00` ✗ |
| `1.005` | `1.01` | `1.004999…` → `1.00` ✗ |
| `2.675` | `2.68` | `2.674999…` → `2.67` ✗ |

Note what HALF_UP means here: **half away from zero**, not banker's rounding. `-1.005` → `-1.01`.

The implementation has three parts:

1. `DecimalLiteral::parse` turns the input into *sign + digit string + integer digit count*, keeping the original text at the decimal level (`plain_string()` feeds error messages).
2. `round_half_up_to_cents` does **character truncation plus a carry test**, nothing else. With `scale` decimal places, let `k = 2 - scale`: `k < 0` drops the `-k` low digits, `k > 0` appends `k` zeros. If the first dropped digit is `>= '5'`, add 1 to the **absolute value**, then restore the sign — always away from zero.
3. Money is exposed only as `Money(i64)` (cents). No path in the crate produces a float.

`1.005 → 1.01` and `2.675 → 2.68` are pinned in `money::tests::half_up_matches_jdk_measurements`, together with the inverse assertion `trap_values_would_differ_under_f64` — that test fails if anyone reintroduces floating point.

### 5.2 Round each entry, then sum

Java calls `setScale(2)` inside the record constructor (line 73); `balanceOf` only adds already-quantized values. So `balanceA=12.01` comes from `10.005 → 10.01` plus `2.004 → 2.00`.

Careful: with that data set, *sum-then-round* gives the same answer (`12.009 → 12.01`), so it proves nothing about ordering. The discriminating case lives in `ledger::tests::round_then_sum_differs_from_sum_then_round`: `0.004 + 0.004 + 0.004` is `0.00` under round-then-sum and `0.01` under sum-then-round.

### 5.3 The `signum()` check must run before quantization

This is the easiest thing to get wrong, and the golden file cannot catch it.

In Java, `0.001` has `signum() == 1`, so it is **accepted** and then stored as `0.00`. Quantize the input to `Money(0)` first and test `<= 0`, and you would wrongly **reject** it.

So `record` takes the amount as `&str`, not as a quantized `Money`, and the flow is strictly: **parse and keep the original text → test the raw sign → only then quantize with HALF_UP**. Locked by `ledger::tests::sub_cent_amount_is_accepted_and_quantized_to_zero`.

### 5.4 Validation order: empty account id wins over everything

Same order as Java lines 60 → 63 → 66 → 69:

1. `account_id` empty → `accountId must not be empty`
2. `amount` null → `amount must not be null`
3. `amount <= 0` (raw sign) → `amount must be positive: {original text}`
4. `epoch_millis < 0` → `epochMillis must not be negative`

**Why this needs dedicated tests:** golden's `err1` / `err2` / `err3` each violate exactly one condition, so a reversed order still passes golden. That was the most hidden defect in this port. Covered by:

- `account_id_error_has_highest_priority` — three inputs that violate several rules at once
- `null_amount_error_outranks_sign_and_timestamp`
- `amount_sign_error_outranks_timestamp`

### 5.5 Error-message discipline

- `NonPositiveAmount` carries the **original decimal text** (`-0.01`, `-0.001`, `-0.010`), never the quantized `0.00` and never an `f64` rendering.
- `NegativeEpochMillis` carries an `epoch_millis` field, but its `Display` **never prints it** — Java's message is the fixed text `epochMillis must not be negative`. Locked by `error::tests::negative_epoch_message_never_contains_value`.

### 5.6 `balance_of` has three states

Mirrors Java's `Optional<BigDecimal>`:

| Situation | Java | Rust | Output |
|---|---|---|---|
| Account does not exist | `Optional.empty()` | `Ok(None)` | `balanceZ=<none>` |
| Account exists, entries summed | `Optional.of(sum)` | `Ok(Some(Money))` | `balanceA=12.01` |

Never use `Some(0)` as a sentinel: `balanceZ` would print `0.00` and the golden file would break.

### 5.7 `7.5` must print as `7.50`

`Money::to_fixed_string` always emits two decimals with zero padding: `750 → "7.50"`, `5 → "0.05"`, `0 → "0.00"`, `-1 → "-0.01"`. Negation uses `i128` so that `i64::MIN` cannot overflow.

### 5.8 `sequence` increments before it is read

The first record returns `1` (golden `seq1=1`). `sequence` is a `u64` bumped inside the lock, and a **failed validation does not consume a number** — matching Java, where `++sequence` sits after all validation. Locked by `failed_record_does_not_consume_sequence`.

### 5.9 `epochMillis = 0` is a valid timestamp

Only `< 0` is rejected. Golden's `seq3=3` and `balanceB=7.50` both depend on that zero-timestamp record; treating `0` as "unset" and rejecting it breaks four golden lines at once.

### 5.10 `accountId` is not trimmed

Java's `isEmpty()` does not trim, so `" "` is a valid id. The Rust side likewise tests only `is_empty()`. Locked by `whitespace_account_id_is_accepted`.

### 5.11 Concurrency: `Arc<Ledger>` with an internal `RwLock`

- Java's `synchronized record` locks the whole object, so the Rust side uses **one lock** covering `sequence + by_account`. `state.sequence += 1` and the entry push must share a critical section; splitting them into two locks creates an intermediate state Java never has.
- `Ledger` exposes only `&self` methods (locking internally), implements `Send + Sync`, and is shared as `Arc<Ledger>`. `ledger_is_send_and_sync` asserts this statically.
- Not `Rc<RefCell<T>>`: ledger state must be shareable across threads, which makes `Arc` + a lock the only correct shape.
- Lock poisoning is not `unwrap`ped: `unwrap_or_else(|p| p.into_inner())` recovers, with a comment explaining why.

Four concurrency tests; only the last two actually have teeth:

| Test | Assertion | Capturing power |
|---|---|---|
| `concurrent_records_have_unique_contiguous_sequences` | 8 threads × 250 records; sequences unique, exactly covering `1..=N`, no lost update on balances | **Weak**: every assertion is commutative, and `seqs` is `sort_unstable()`-ed, erasing order |
| `concurrent_readers_see_consistent_snapshots` | 1 continuous writer + 4 concurrent readers; entry count monotonic, balance never exceeds entry count, no lost update at the end | Medium (an earlier version passed vacuously with no writer) |
| `sequence_order_matches_insertion_order_per_account` | Entries in one account appear in arrival order, no duplicates, no losses | **Strong**: non-commutative invariant; captures 5/5 under mutants B and D |
| `sequence_minus_one_equals_entries_before_insert` | Fails when a `seq` is allocated but the entry count falls short | **Strong**: hits "ticket allocation split from insertion" directly; reports "sequence 71 allocated but account holds 70 records" |

> Mutation method: split `record`'s critical section into two separate `write()` calls (simulating a real race), run 5 times, count captures. Before the fix the old tests survived **0/5**; after it they capture **5/5**. This improvement came out of the adversarial review in `report/03-verification.md` §4.3.
>
> **Not covered:** mutant A (`checked_add(1)` → `wrapping_add(1)`) still survives. Triggering it needs 2^64 writes, which is physically untestable. That branch is "known untestable", not a test gap.

### 5.12 Overflow is checked, never wrapped

Java's `BigDecimal` does not overflow; `i64` does. Every path that can overflow fails explicitly:

| Location | Handling |
|---|---|
| Amount quantization | `checked_mul` / `checked_add` → `AmountOverflow` |
| Balance summation | `checked_add` → `BalanceOverflow` |
| Sequence increment | `checked_add` → `CountOverflow` |

Java's `int totalEntries()` is a **defect** — past `i32::MAX` it wraps silently into negative numbers. The Rust side returns `usize` and errors beyond the `i32` range. That is a deliberate repair, not a faithful bug copy, and it is safe because golden only checks `total=3`. The divergence is recorded in code comments and in §8.

### 5.13 Why `RwLock` and not the `Mutex` from `01-mapping.md`

`report/01-mapping.md` §1.4 and §5.3 decide:

> "**Conclusion: `std::sync::Mutex<LedgerInner>`, coarse-grained, one lock.**"
> "Why not `RwLock`: its payoff assumes reads far outnumber writes … the payoff is negative."

**The implementation uses `RwLock`** (`state: RwLock<LedgerState>` in `src/ledger.rs`). That is an undeclared decision drift, found by `report/03-verification.md` §4.1 (D-4). Recorded here:

| Item | Content |
|---|---|
| **Actual choice** | `RwLock<LedgerState>` |
| **Stated rationale at the time** | "Read-heavy: `balance_of` / `total_entries` / `format_time` are read-only, so `RwLock` lets readers run in parallel" |
| **Problem with that rationale** | It directly contradicts 01-mapping's judgment that reads and writes are equally frequent and `record` is the hot path. Both cannot be true |
| **Acceptable semantically?** | **Yes.** Key fact: in Java only `record` is `synchronized`; `balanceOf` / `formatTime` / `totalEntries` have **no synchronization at all**. Since the read path is unlocked in Java, adding `read()` on the Rust side is strictly **stronger**, never weaker |
| **Observable difference** | None. No output changed and no guarantee Java provided was weakened |
| **Risk** | (1) Decision record and code disagree, which misleads future maintainers. (2) `RwLock` writer-starvation fairness depends on the platform (SRWLock on Windows); this program has no observable starvation consequence |
| **Why not revert to `Mutex`** | It would churn every concurrency test for zero semantic gain, and the current `RwLock` is validated by four concurrency tests plus mutation testing. Recording the deviation beats an unprofitable code shake-up |
| **If the read/write ratio ever inverts** | Remove the global `sequence` first (it is a natural global serialization point), then revisit lock granularity |

**Standing rule:** any future mismatch between implementation and a `01-mapping` decision needs a section like this one in the same change. Letting both coexist silently is exactly the "decision drift" a cross-language refactor pipeline must avoid.

---

## 6. Timezone limitation

This crate does **not** use system tzdata. It implements a fixed `UTC+8` offset and the Gregorian conversion itself.

### 6.1 The exact contract

Byte-identical output is guaranteed **only for `epoch_millis >= 694_224_000_000`** — that is `1992-01-01T00:00:00Z`, or 1992-01-01 08:00 Beijing time — **and later**. The bound is frozen as `datetime::CONTRACT_SAFE_FROM_MILLIS`.

### 6.2 Why "no DST after 1991" was wrong

Earlier versions of this document and the `datetime.rs` comments claimed "`Asia/Shanghai` has used no daylight saving since 1991". **That is inaccurate.** Measured against the JDK 25 bundled tzdb (`verify-tmp/java/TzBoundary.java`), China observed DST for **six years, 1986–1991**, and **1991 still had DST**:

| Year | DST window (measured) | Offset |
|---|---|---|
| 1986 | 05-04 → 09-14 | `+09:00` |
| 1987 | 04-12 → 09-13 | `+09:00` |
| 1988 | 04-17 → 09-11 | `+09:00` |
| 1989 | 04-16 → 09-17 | `+09:00` |
| 1990 | 04-15 → 09-16 | `+09:00` |
| 1991 | 04-14 → 09-15 | `+09:00` |
| 1992 onwards | no DST | `+08:00` |

Measured divergences (`report/03-verification.md` §5.4):

| `epoch_millis` | Java output | This crate | Difference |
|---|---|---|---|
| `578_448_000_000` | `1988-05-01 09:00:00 [+09:00]` | `1988-05-01 08:00:00` | **1 hour** |
| `683_010_000_000` | `1991-08-24 14:00:00 [+09:00]` | `1991-08-24 13:00:00` | 1 hour |
| `-3_153_600_000_000` | `1870-01-25 08:05:43 [+08:05:43]` | `1870-01-25 08:00:00` | 5 min 43 s (local mean time before 1901) |

These divergences are pinned by `historical_dst_outside_contract_zone`. They are not a known defect left unguarded: change the constant or add a DST rule and that test turns red immediately.

### 6.3 Why there is no DST rule table

1. Zero dependencies is a hard constraint (crates.io is unreachable).
2. An exact replica needs the precise switch instant for every year — 12 transitions across 1986–1991. Hard-coding historical dates from memory invites **silent errors** far more than honestly narrowing the contract does.
3. Golden only uses 2025 and `epochMillis = 0`, both inside the safe zone.

**Not supported:** any instant before `1992-01-01`, and any zone other than `Asia/Shanghai`. Note that `ZoneId.of("UTC")` and `ZoneId.of("+08:00")` are legal in Java but **rejected** here.

If that ever needs widening, move to a library with bundled tzdata (`chrono` + `chrono-tz`, whose tzdb is compiled into the binary rather than read from the host zoneinfo) and turn `TimeZone` into an enum or a trait.

### 6.4 Negative milliseconds round down

Conversion uses `div_euclid`, not `/`. Negative milliseconds must floor to the previous second (`-1 ms` belongs to the last millisecond of second `-1`), matching Java's `Instant.atZone`.

---

## 7. Test inventory (56 tests)

| Location | Count | Coverage |
|---|---|---|
| `src/error.rs` | 3 | Byte-exact messages, negative timestamp never leaking its value, usable as `std::error::Error` |
| `src/money.rs` | 11 | All measured JDK HALF_UP values, f64 counter-proof, zero padding, tiny values, sign, scientific notation, invalid input, overflow, **leading-zero / negative-zero normalization (D-1 guard)** |
| `src/datetime.rs` | 8 | Golden instant, epoch zero, negative-millisecond flooring, leap-year boundaries, offset, timezone parsing, null rejection, **historical DST boundary (D-2 guard)** |
| `src/ledger.rs` | 25 | Sequence numbers, round-then-sum, three-state balance, validation order (incl. multi-violation), sub-cent amounts, overflow, **4 concurrency tests (2 with strong capturing power)** |
| `src/main.rs` | 3 | `<none>` semantics, the fallback branch, end-to-end golden lines |
| `tests/golden.rs` | 5 | Real binary stdout byte for byte, line count, per-line report, LF-only, key lines |
| doctest | 1 | The `lib.rs` quick-start example |

Total: 47 (lib) + 3 (bin) + 5 (integration) + 1 (doctest) = **56**.

Test modules share one parsing helper — a fixture that must fail loudly if it is wrong:

```rust
fn lit(text: &str) -> DecimalLiteral {
    DecimalLiteral::parse(text).expect("test fixture should be a valid decimal literal")
}
```

**The double gate on `unwrap()` / `expect()`** (`[lints.clippy]` in `Cargo.toml`):

```toml
unwrap_used = "warn"
expect_used = "warn"
```

CI upgrades both to errors via `cargo clippy --all-targets -- -D warnings`. The conflict: `--all-targets` also lints `#[cfg(test)]`, while the project rules **permit** annotated `expect("...")` in tests. Three precise exemptions give "blocked in production, allowed in tests":

| Location | Exemption | Scope |
|---|---|---|
| `src/lib.rs` | `#![cfg_attr(test, allow(clippy::expect_used))]` | lib test builds |
| `src/main.rs` | `#[allow(clippy::expect_used)]` on `mod tests` | bin test module |
| `tests/golden.rs` | `#![allow(clippy::expect_used)]` at file header | integration test crate root |

**Verified that the gate bites:** insert `v.expect("x")` into a production function (`v` from a parameter, so `unnecessary_literal_unwrap` does not catch it first) and `cargo clippy --all-targets -- -D warnings` exits **101**, naming `expect-used`. Remove the probe and `cargo test` is green on all 56. (Before the fix the same probe exited **0** — production `expect()` bypassed the gate entirely; see D-8.)

---

## 8. Known differences from Java

| # | Java | Rust | Reason |
|---|---|---|---|
| 1 | `BigDecimal`, arbitrary precision | `i64` cents, error past the limit | Fixed point is the only way to get byte-predictable output (§5.1); `i64` cents still covers about ±9.2×10^16 yuan |
| 2 | `int totalEntries()` wraps silently | `CountOverflow` past `i32::MAX` | Repairing the defect instead of copying it (§5.12) |
| 3 | `ZoneId` accepts any IANA zone (incl. `UTC`, `+08:00`) | Fixed `UTC+8`, and only `"Asia/Shanghai"` is accepted | Zero dependencies (§6). **`ZoneId.of("UTC")` is legal in Java and rejected here** |
| 4 | `record` takes a `BigDecimal` | `record` takes a `&str` | The sign must be tested on the raw value, and the error must carry the original text (§5.3, §5.5) |
| 5 | Throws `IllegalArgumentException` | Returns `Result<_, LedgerError>` | Hard project constraint |
| 6 | `balanceOf(null)` throws NPE; `balanceOf("")` returns `<none>` | No null branch (unrepresentable); `balance_of("")` returns `Ok(None)` | Rust `&str` has no null, so that branch cannot exist. **Note `""` yields `<none>` on both sides — do not read this row as "null equals empty string"** |
| 7 | `Entry.toString()` (dead code) | `Display` kept, same wording | Preserves the author's intent and helps diagnostics |
| 8 | Historical zones before 1992 (1986–1991 DST, `+08:05:43` before 1901) | Always rendered as `UTC+8` | Zero dependencies, and no hard-coded historical switch instants from memory (§6.2, §6.3). **Pinned by tests** |
| 9 | `record("A", "abc")` throws `NumberFormatException` (JDK wording, outside the compatibility contract) | Returns `MalformedAmount { input }`; message `amount is not a valid decimal literal: abc` | **D-3 fixed.** A malformed literal and an out-of-range value are separate variants (`MalformedAmount` vs `AmountOverflow`), because the caller's fix differs: change the input text vs change the magnitude. Merging them loses diagnosability |

---

## 9. Non-equivalent input domains

The acceptance result does **not** cover the following domains:

| Input domain | This crate | Java |
|---|---|---|
| `\|amount\| > 92_233_720_368_547_758.07` yuan | `AmountOverflow` | Computes it normally (`BigDecimal`, arbitrary precision) |
| `epochMillis < 694_224_000_000` (before 1992) | Rendered at fixed `UTC+8` | Rendered with historical DST / local mean time |
| Zone other than `"Asia/Shanghai"` | Rejected | Any legal `ZoneId` accepted |
| More than 2^64 writes (`CountOverflow` branch) | Physically untestable | No such concept |
| `epochMillis > 253_402_300_799_000` (after year 10000) | Renders `292278994-08-17 …` (no `+` prefix) | `+292278994-08-17 …` (with `+` prefix) |
| `epochMillis == i64::MIN` (extreme overflow domain) | `-292275055-05-17 00:47:04` | `+292275056-05-17 00:52:47` |

> The last two rows were **measured during the 2026-12-28 availability re-verification** and were not covered by the Step 3 differential cases (which concentrated on 1970–2025). They trigger only when the year exceeds 9999 or the timestamp sits at the 64-bit extreme; no real ledger data lands there. Since the divergence was measured, it is recorded rather than hidden. `DateTimeFormatter`'s `yyyy` emits `+` for years beyond four digits (ISO 8601 expanded years); the hand-written `format!` here does not implement that prefix.

---

## 10. Acceptance results

| Command | Result |
|---|---|
| `cargo build` | Succeeds, zero warnings |
| `cargo test` | **56 passed / 0 failed** (lib 47 + bin 3 + golden 5 + doctest 1); release mode also 56 |
| `cargo clippy --all-targets -- -D warnings` | Zero warnings (verified by a full rebuild after `cargo clean`) |
| `cargo run` vs golden | 11 lines byte-identical (**206 bytes**, no diff) |

### Don't compare bytes with PowerShell's `>`

**Do not** capture output with PowerShell's `>` redirect: it writes UTF-16 with a BOM and produces a bogus "436 bytes differ" result. Use `cmd /c "exe > out.bin"`, or compare with `[System.IO.File]::ReadAllBytes`. A verifier review has already made this exact false-positive mistake.

```powershell
# correct: raw bytes, no BOM, no re-encoding
cmd /c "target\debug\account-ledger.exe > out.bin"

$bytes = [System.IO.File]::ReadAllBytes("out.bin")
$bytes.Length                # 206
($bytes -contains 13)        # False — LF only, no CR
```

The golden baseline itself is the `GOLDEN` constant in `tests/golden.rs` (captured from a real Java run), and `stdout_matches_golden_byte_for_byte` compares it against the binary's actual stdout, trailing newline included.
