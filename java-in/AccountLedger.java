import java.math.BigDecimal;
import java.math.RoundingMode;
import java.time.Instant;
import java.time.ZoneId;
import java.time.ZonedDateTime;
import java.time.format.DateTimeFormatter;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.ConcurrentHashMap;

/**
 * 示例 Java 代码：账户账本。
 *
 * 覆盖 Java→Rust 迁移中最容易翻车的语义点：
 *  - Optional / null  → Option<T>
 *  - synchronized      → Arc<Mutex<T>>
 *  - BigDecimal 金额    → rust_decimal 或定点整数（禁止 f64）
 *  - 时区/时间          → chrono DateTime<Utc> + 显式时区
 *  - IllegalArgumentException → thiserror 具体错误类型
 *  - int 溢出 / 负值校验 → checked_add / i64
 */
public class AccountLedger {

    /** 账本条目：金额用 BigDecimal，时间用 UTC 毫秒。 */
    public static final class Entry {
        public final String accountId;
        public final BigDecimal amount;
        public final long epochMillis;

        public Entry(String accountId, BigDecimal amount, long epochMillis) {
            this.accountId = accountId;
            this.amount = amount;
            this.epochMillis = epochMillis;
        }

        @Override
        public String toString() {
            return accountId + " " + amount.setScale(2, RoundingMode.HALF_UP).toPlainString() + " @" + epochMillis;
        }
    }

    private final Map<String, List<Entry>> byAccount = new ConcurrentHashMap<>();
    private final ZoneId displayZone;
    private long sequence = 0L;

    public AccountLedger(ZoneId displayZone) {
        if (displayZone == null) {
            throw new IllegalArgumentException("displayZone must not be null");
        }
        this.displayZone = displayZone;
    }

    /**
     * 记账。金额必须为正；空账户会被自动创建。
     * synchronized 保证 sequence 与列表追加的原子性。
     */
    public synchronized long record(String accountId, BigDecimal amount, long epochMillis) {
        if (accountId == null || accountId.isEmpty()) {
            throw new IllegalArgumentException("accountId must not be empty");
        }
        if (amount == null) {
            throw new IllegalArgumentException("amount must not be null");
        }
        if (amount.signum() <= 0) {
            throw new IllegalArgumentException("amount must be positive: " + amount.toPlainString());
        }
        if (epochMillis < 0) {
            throw new IllegalArgumentException("epochMillis must not be negative");
        }
        long seq = ++sequence;
        Entry entry = new Entry(accountId, amount.setScale(2, RoundingMode.HALF_UP), epochMillis);
        byAccount.computeIfAbsent(accountId, k -> new ArrayList<>()).add(entry);
        return seq;
    }

    /** 查询余额；账户不存在时返回 Optional.empty()，而不是 0。 */
    public Optional<BigDecimal> balanceOf(String accountId) {
        List<Entry> entries = byAccount.get(accountId);
        if (entries == null) {
            return Optional.empty();
        }
        BigDecimal sum = BigDecimal.ZERO;
        for (Entry e : entries) {
            sum = sum.add(e.amount);
        }
        return Optional.of(sum.setScale(2, RoundingMode.HALF_UP));
    }

    /** 把 epoch 毫秒渲染成展示时区的 "yyyy-MM-dd HH:mm:ss" 字符串。 */
    public String formatTime(long epochMillis) {
        ZonedDateTime zdt = Instant.ofEpochMilli(epochMillis).atZone(displayZone);
        return zdt.format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss"));
    }

    /** 统计条目数；注意这里用 int 累加，是溢出风险点。 */
    public int totalEntries() {
        int total = 0;
        for (List<Entry> list : byAccount.values()) {
            total += list.size();
        }
        return total;
    }

    /** 演示用入口，输出即 golden 基准。 */
    public static void main(String[] args) {
        AccountLedger ledger = new AccountLedger(ZoneId.of("Asia/Shanghai"));
        System.out.println("seq1=" + ledger.record("A-1", new BigDecimal("10.005"), 1735660800000L));
        System.out.println("seq2=" + ledger.record("A-1", new BigDecimal("2.004"), 1735664400000L));
        System.out.println("seq3=" + ledger.record("B-9", new BigDecimal("7.5"), 0L));

        System.out.println("balanceA=" + ledger.balanceOf("A-1").map(BigDecimal::toPlainString).orElse("<none>"));
        System.out.println("balanceB=" + ledger.balanceOf("B-9").map(BigDecimal::toPlainString).orElse("<none>"));
        System.out.println("balanceZ=" + ledger.balanceOf("Z-0").map(BigDecimal::toPlainString).orElse("<none>"));
        System.out.println("time=" + ledger.formatTime(1735660800000L));
        System.out.println("total=" + ledger.totalEntries());

        try {
            ledger.record("", new BigDecimal("1"), 0L);
        } catch (IllegalArgumentException e) {
            System.out.println("err1=" + e.getMessage());
        }
        try {
            ledger.record("A-1", new BigDecimal("-0.01"), 0L);
        } catch (IllegalArgumentException e) {
            System.out.println("err2=" + e.getMessage());
        }
        try {
            ledger.record("A-1", new BigDecimal("1"), -5L);
        } catch (IllegalArgumentException e) {
            System.out.println("err3=" + e.getMessage());
        }
    }
}
