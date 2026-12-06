Per 1,000,000 attack messages; median (5th–95th percentile) over 20,000 draws.
Negative excess means fewer than today (provider suppression also catches today's lures).

- **P0** As built: SPF-pass issuance, pay page takes payment
- **P1** + issuance and reputation need DKIM aligned with MAIL FROM
- **P2** + pay page takes no payment; it sends you to your provider
- **P3** + the provider's own UI is the only place to pay (bounce links aren't the path)
- **P4** + providers suppress backscatter challenges and detected toll domains

### A. Forged 'your email was rejected, pay here' notices

| Policy | Cards captured: today | With ECONFRI | Excess over today | Payment-request bounces to bystanders: today | With ECONFRI | Paid to the receiver |
|---|---|---|---|---|---|---|
| P0 | 3,727 (1,465–8,388) | 7,568 (2,836–17,757) | 3,758 (1,165–9,990) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P1 | 3,727 (1,465–8,388) | 7,568 (2,836–17,757) | 3,758 (1,165–9,990) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P2 | 3,727 (1,465–8,388) | 3,727 (1,465–8,388) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P3 | 3,727 (1,465–8,388) | 3,727 (1,465–8,388) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P4 | 3,727 (1,465–8,388) | 3,727 (1,465–8,388) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |

### B. Toll receiver, organic inbound

| Policy | Cards captured: today | With ECONFRI | Excess over today | Payment-request bounces to bystanders: today | With ECONFRI | Paid to the receiver |
|---|---|---|---|---|---|---|
| P0 | 7,849 (3,408–14,755) | 200,426 (110,694–318,236) | 191,974 (102,422–310,269) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P1 | 7,849 (3,408–14,755) | 200,426 (110,694–318,236) | 191,974 (102,422–310,269) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P2 | 7,849 (3,408–14,755) | 90,382 (47,442–152,736) | 81,883 (39,984–143,584) | 0 (0–0) | 0 (0–0) | $3,786 ($1,981–$5,976) |
| P3 | 7,849 (3,408–14,755) | 18,414 (8,940–34,905) | 9,989 (2,666–25,130) | 0 (0–0) | 0 (0–0) | $3,786 ($1,981–$5,976) |
| P4 | 7,849 (3,408–14,755) | 4,821 (1,616–12,283) | -2,823 (-9,096–4,105) | 0 (0–0) | 0 (0–0) | $986 ($349–$2,216) |

### C. Toll receiver + spoofed backscatter (your domain)

| Policy | Cards captured: today | With ECONFRI | Excess over today | Payment-request bounces to bystanders: today | With ECONFRI | Paid to the receiver |
|---|---|---|---|---|---|---|
| P0 | 4,937 (1,994–10,206) | 17,415 (7,678–34,256) | 12,253 (2,275–28,500) | 600,016 (393,380–803,915) | 600,016 (393,380–803,915) | $0 ($0–$0) |
| P1 | 4,937 (1,994–10,206) | 17,415 (7,678–34,256) | 12,253 (2,275–28,500) | 600,016 (393,380–803,915) | 600,016 (393,380–803,915) | $0 ($0–$0) |
| P2 | 4,937 (1,994–10,206) | 7,822 (3,352–16,188) | 2,782 (-2,650–10,315) | 600,016 (393,380–803,915) | 600,016 (393,380–803,915) | $0 ($0–$0) |
| P3 | 4,937 (1,994–10,206) | 5,094 (2,363–9,863) | 300 (-2,650–1,603) | 600,016 (393,380–803,915) | 600,016 (393,380–803,915) | $0 ($0–$0) |
| P4 | 4,937 (1,994–10,206) | 1,189 (416–2,907) | -3,607 (-8,053–-1,234) | 600,016 (393,380–803,915) | 140,543 (59,596–272,372) | $0 ($0–$0) |

### D. Honest receivers + spoofed backscatter (your domain)

| Policy | Cards captured: today | With ECONFRI | Excess over today | Payment-request bounces to bystanders: today | With ECONFRI | Paid to the receiver |
|---|---|---|---|---|---|---|
| P0 | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | 181,786 (73,968–333,559) | $130 ($42–$315) |
| P1 | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P2 | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P3 | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |
| P4 | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | 0 (0–0) | $0 ($0–$0) |

### E. Reputation poisoning by spoofing your domain

| Policy | Share of your legitimate first contacts challenged at a spoofed-to receiver |
|---|---|
| P0 | 10.3% (0.8%–46.7%) |
| P1 | 0.0% (0.0%–0.0%) |
| P2 | 0.0% (0.0%–0.0%) |
| P3 | 0.0% (0.0%–0.0%) |
| P4 | 0.0% (0.0%–0.0%) |

### Transition: direct payment until the sender's provider supports ECONFRI

Rows: how normal paying from a bounce link has become (grows with receiver adoption).
Columns: share of senders whose provider has published ECONFRI support, so they pay
only in its UI, matched to sent mail (P3 rules); the rest pay directly from the link
(P1 receiver-side rules). Median excess card captures per 1,000,000 attack messages.

| Habit normal \ provider adoption | 0% | 25% | 50% | 75% | 90% | 100% |
|---|---|---|---|---|---|---|
| 5% | 5,338 | 6,561 | 7,728 | 8,906 | 9,638 | 10,128 |
| 25% | 32,831 | 27,279 | 21,701 | 15,871 | 12,383 | 10,128 |
| 50% | 79,002 | 61,980 | 44,925 | 27,685 | 17,082 | 10,128 |
| 75% | 138,076 | 106,367 | 74,509 | 42,608 | 23,166 | 10,128 |
| 100% | 210,079 | 160,233 | 110,448 | 60,548 | 30,616 | 10,128 |

### Card captures, all scenarios, excess over today

| Policy | Excess cards captured | Excess value to scammers |
|---|---|---|
| P0 | 210,079 (118,824–329,952) | $39,195,496 ($16,156,270–$84,062,856) |
| P1 | 210,079 (118,824–329,952) | $39,195,496 ($16,156,270–$84,062,856) |
| P2 | 85,204 (42,053–147,837) | $15,805,373 ($5,930,324–$36,421,659) |
| P3 | 10,128 (2,214–25,935) | $1,841,746 ($360,547–$5,879,294) |
| P4 | -6,373 (-16,182–1,603) | -$1,137,999 (-$3,711,736–$294,261) |
