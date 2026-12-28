# decaf

**English** | [简体中文](README.zh-CN.md)

**Caffeine-free Java.**

A Java ledger's observable behaviour — `BigDecimal` HALF_UP rounding, `synchronized`
mutual exclusion, `Optional` three-state semantics, `ZoneId` formatting — rebuilt in
dependency-free Rust, verified **byte-for-byte** against the original Java program.

The name is the thesis: Java is coffee, `decaf` is coffee stripped of its defining
ingredient. Same taste, no runtime.

---

## What is in this repository

Two things, intentionally kept together:

| Part | Path | What it is |
|---|---|---|
| **The port** | `rust-port/` | A zero-dependency Rust crate (`account-ledger`) that reproduces a Java ledger exactly |
| **The method** | `report/`, `PROMPT.md` | The multi-agent refactoring pipeline that produced it, including its adversarial review |

The port is the artefact. The pipeline is the reusable part.

---

## Quick start

```powershell
cd rust-port

cargo run                                   # prints the 11-line / 206-byte golden baseline
cargo test                                  # 56 tests
cargo clippy --all-targets -- -D warnings   # gate: must be zero warnings
```

Use it as a library:

```rust
use account_ledger::{Ledger, TimeZone};

fn main() -> Result<(), account_ledger::LedgerError> {
    let ledger = Ledger::new(TimeZone::AsiaShanghai);
    let seq = ledger.record("A-1", Some("10.005"), 1_735_660_800_000)?; // seq == 1
    if let Some(balance) = ledger.balance_of("A-1")? {
        println!("{}", balance.to_fixed_string()); // "10.01"
    }
    Ok(())
}
```

**Amounts are passed as strings, not numbers.** This is deliberate: Java's `signum()`
check runs on the *original* value, so `0.001` is accepted and stored as `0.00`, and
error messages must echo the original text (`amount must be positive: -0.01`). Once
you convert to a number first, both behaviours become impossible to reproduce.

---

## Verification

Every claim below was re-run from a clean tree, in both `debug` and `release`.

| Gate | Command | Result |
|---|---|---|
| Build | `cargo build` | pass |
| Tests | `cargo test` | **56 passed / 0 failed** |
| Lint | `cargo clean && cargo clippy --all-targets -- -D warnings` | **zero warnings** |
| Behaviour | binary stdout vs `java-in/golden.txt` | **206 bytes identical**, matching SHA-256 |
| Reuse | external crate depending on it via `path` | compiles and runs |
| Docs | `cargo doc` | pass |

---

## The three traps worth knowing

These are the reasons a naive port fails while still passing its own tests.

### 1. `f64` silently corrupts money

Java `BigDecimal` rounds the *decimal* value; binary floating point rounds an approximation.
Measured against JDK 25: `1.005 → 1.01` and `2.675 → 2.68`. With `f64`, both come out one
cent short (`1.00`, `2.67`), and `balanceA` collapses from `12.01` to `12.00`. Amounts are
therefore `i64` cents throughout, with HALF_UP implemented as *half-away-from-zero*.

### 2. Validate the sign *before* quantising

`0.001` has `signum() == 1`, so Java accepts it and stores `0.00`. Quantise first and you
reject it — a silent behavioural fork that no golden line would catch.

### 3. Check order is invisible to a passing test suite

The three golden error lines each violate exactly one precondition. Reorder the checks and
**all 56 tests still pass** while the semantics are wrong. Only multi-violation cases
(e.g. `record("", "-0.01", -5)` must report `accountId`) pin the ordering down.

---

## A note on test quality

The concurrency tests originally passed under mutation testing without ever failing:
removing `checked_add`, splitting the critical section — all survived. The reason is that
every assertion compared **commutative** quantities (sorted sequence sets, counts, sums).

After adding a non-commutative invariant (`seq - 1 == entries before insertion`), the
split-critical-section mutant is caught 5 times out of 5.

> A passing test is not the same thing as an effective test.

---

## Known divergences from Java

Documented rather than hidden.

| Area | Java | This crate | Why |
|---|---|---|---|
| `totalEntries()` overflow | `int` silently wraps past 2^31 | `usize` + `CountOverflow` | Fixing a defect, not replicating it |
| Timezone history | Full IANA rules (China had DST 1986–1991) | Fixed `+08:00` | Contract narrowed to dates ≥ 1992-01-01 |
| Malformed amount | `NumberFormatException` | `MalformedAmount` variant | Separated from overflow for diagnosability |
| Concurrency primitive | `synchronized` (full exclusion) | `RwLock` (concurrent reads) | Semantically benign; deviation recorded in `rust-port/README.md` |
| Years beyond 9999 | `+292278994-08-17` | `292278994-08-17` | ISO 8601 extended-year sign not implemented |

---

## Repository layout

```text
.
├── LICENSE                   # MIT
├── PROMPT.md                 # the driving prompt, formalised
├── README.md                 # this file (English)
├── README.zh-CN.md           # 中文说明
├── .gitattributes            # pins golden.txt to LF, never rewrite it
├── java-in/                  # Java source + recorded golden output
├── report/
│   ├── 01-mapping.md         # Step 1: translation mapping (Chinese)
│   └── 03-verification.md    # Step 3: adversarial review (Chinese)
├── rust-port/                # Step 2: the crate
│   ├── README.md             # crate docs (English)
│   ├── README.zh-CN.md       # crate docs (Chinese)
│   ├── src/
│   └── tests/golden.rs
└── usability-check/          # external consumer proving the API is usable
```

`report/*.md` are working documents from the refactoring session and remain in Chinese.

---

## License

MIT — see [LICENSE](LICENSE).
