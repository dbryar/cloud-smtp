#!/usr/bin/env python3
"""Abuse model for ECONFRI payment challenges. Standard library only.

Question: does ECONFRI give scammers anything they don't already have? For each attack
scenario it estimates the harm in a world with ECONFRI under four policies, and the same
attack today (no ECONFRI), per 1,000,000 attack messages. Parameters are uncertain, so
each is a triangular range (low, mode, high) and the model runs a Monte Carlo over them.

Run:  python3 abuse_model.py            (prints the tables in abuse-model.md)
      python3 abuse_model.py --draws N  (default 20000)

Design: docs/design/concepts/challenge-flow/abuse-model.md
"""

import argparse
import random
import statistics

N = 1_000_000  # attack messages per scenario

# (low, mode, high). Sources and reasoning in abuse-model.md, "Parameters".
P = {
    # Delivery to the inbox
    "d_forged": (0.05, 0.15, 0.40),  # forged bounce sent directly by the scammer
    "d_ndr": (0.85, 0.95, 0.99),  # genuine bounce for mail the user sent
    "d_backscatter": (0.30, 0.60, 0.90),  # genuine bounce for mail the user did NOT send
    # Clicking a link in a bounce
    "click_forged": (0.02, 0.054, 0.10),  # Fortra 2025: 5.42% click
    "click_url_today": (0.005, 0.02, 0.05),  # URL in a reject today (nobody expects one)
    "click_own_econfri": (0.10, 0.25, 0.50),  # own bounce, pay links expected
    "click_backscatter": (0.01, 0.03, 0.08),  # bounce for mail you didn't send
    # Entering card details after clicking
    "submit_phish": (0.20, 0.37, 0.50),  # Fortra 2025: 1.99% of 5.42% clickers
    "submit_expected": (0.60, 0.80, 0.95),  # paying on the page IS the expected step
    # Normalization: uplift on clicking a forged lure once pay-in-bounce is normal
    "uplift": (0.2, 1.0, 2.0),
    # P3+: share of the bounce-link clicking habit that persists even though the provider's
    # UI is the way to pay (non-aware providers still show links; habits linger)
    "residual_habit": (0.0, 0.10, 0.30),
    # Payment through the provider (P2+), for mail the user did send
    "provider_confirm": (0.05, 0.15, 0.30),
    # Provider hygiene (P3)
    "backscatter_shown": (0.05, 0.20, 0.50),  # challenge links left in backscatter
    "toll_before_detect": (0.05, 0.20, 0.60),  # toll challenges shown before suppression
    # Honest receivers challenging spoofed first contacts (needs a poisoned domain)
    "q_honest_challenge": (0.05, 0.30, 0.60),
    # Value to the scammer of one captured card (USD)
    "card_value": (50, 150, 400),
    # Reputation poisoning (scenario E)
    "complaint_rate": (0.0005, 0.002, 0.01),  # per delivered spoofed message
    "spoofs_per_receiver": (20, 100, 500),
    "real_addresses": (0.3, 0.7, 1.0),  # share of spoofs using real user addresses
    "borderline": (0.05, 0.10, 0.25),  # legit mail tipped under 50 by any small penalty
}

TOLL_PRICE = 0.025  # USD: price at score 25 on the published curve
POLICIES = ["P0", "P1", "P2", "P3", "P4"]
POLICY_NAMES = {
    "P0": "As built: SPF-pass issuance, pay page takes payment",
    "P1": "+ issuance and reputation need DKIM aligned with MAIL FROM",
    "P2": "+ pay page takes no payment; it sends you to your provider",
    "P3": "+ the provider's own UI is the only place to pay (bounce links aren't the path)",
    "P4": "+ providers suppress backscatter challenges and detected toll domains",
}


def draw(rng):
    return {k: rng.triangular(lo, hi, mode) for k, (lo, mode, hi) in P.items()}


def lerp(a, b, t):
    return a + (b - a) * t


def scenarios(x, policy, norm=1.0):
    """Harm per scenario. Returns {scenario: (today, econfri)} for each metric.

    `norm` (0..1) is how normal "pay from the link in your bounce" has become, which grows
    with receiver adoption: 0 = nobody has seen one, 1 = everyone expects them. It scales
    the direct-payment paths (P0, P1) between today's behaviour and the full habit.
    """
    p = POLICIES.index(policy)
    uplift = 1 + x["uplift"] * norm if p < 2 else 1.0  # P2+: the genuine flow never asks for a card on a page
    out = {}

    # A. Forged "your email was rejected, pay here" sent directly by the scammer.
    today = N * x["d_forged"] * x["click_forged"] * x["submit_phish"]
    econ = N * x["d_forged"] * min(1.0, x["click_forged"] * uplift) * x["submit_phish"]
    out["A"] = {"cards": (today, econ), "requests_to_bystanders": (0, 0), "toll_usd": (0, 0)}

    # B. Toll receiver, organic inbound: real people write to the scammer's domain, which
    #    challenges everyone. Genuine bounces from the senders' own providers carry its link.
    #    Today the same operator can already put a phishing URL in its reject text.
    today = N * x["d_ndr"] * x["click_url_today"] * x["submit_phish"]
    if p < 2:  # paying on the linked page is the expected step, so conversion is high
        click = lerp(x["click_url_today"], x["click_own_econfri"], norm)
        submit = lerp(x["submit_phish"], x["submit_expected"], norm)
        cards = N * x["d_ndr"] * click * submit
        toll = 0.0
    else:  # the expected step is "confirm in your provider"; a card form is abnormal
        # P2: people still reach the explainer by clicking the bounce link, so clicking
        # bounce links is normal. P3+: the provider shows the request itself, so clicking a
        # link in a bounce is no more normal than today.
        habit = 1.0 if p == 2 else x["residual_habit"]
        click = x["click_url_today"] + habit * (x["click_own_econfri"] - x["click_url_today"])
        shown = x["toll_before_detect"] if p == 4 else 1.0
        cards = N * x["d_ndr"] * click * x["submit_phish"] * shown
        toll = N * x["d_ndr"] * x["provider_confirm"] * shown * TOLL_PRICE
    out["B"] = {"cards": (today, cards), "requests_to_bystanders": (0, 0), "toll_usd": (0, toll)}

    # C. Toll receiver + spoofed backscatter: the scammer sends as the victim's domain
    #    through shared infrastructure that passes SPF (BreakSPF), to its own toll domain.
    #    The shared relay's genuine bounces land in the victim users' mailboxes. A malicious
    #    receiver ignores receiver-side rules, so P1 doesn't help here.
    today = N * x["d_backscatter"] * x["click_url_today"] * x["submit_phish"]
    reqs = N * x["d_backscatter"]
    if p < 2:
        click = lerp(min(x["click_backscatter"], x["click_url_today"]), x["click_backscatter"], norm)
        cards = reqs * click * lerp(x["submit_phish"], x["submit_expected"], norm)
    else:  # no sent message to match, so the provider path can't pay; card form is abnormal
        base = min(x["click_backscatter"], x["click_url_today"])
        habit = 1.0 if p == 2 else x["residual_habit"]
        click = base + habit * (x["click_backscatter"] - base)
        shown = x["backscatter_shown"] if p == 4 else 1.0
        reqs *= shown
        cards = reqs * click * x["submit_phish"]
    # Today a malicious server can already reject with any text, URL included, and the
    # same shared-infrastructure spoof already lands those bounces on the victim.
    out["C"] = {
        "cards": (today, cards),
        "requests_to_bystanders": (N * x["d_backscatter"], reqs),
        "toll_usd": (0, 0),
    }

    # D. Honest receivers + spoofed backscatter: the scammer spoofs the victim domain to
    #    honest ECONFRI domains. Bystanders get genuine payment requests from honest
    #    receivers (money to innocent receivers, confusion, and normalization).
    q = 0.0 if p >= 1 else x["q_honest_challenge"]  # P1: no aligned DKIM, no 402
    reqs = N * x["d_backscatter"] * q
    if p == 4:
        reqs *= x["backscatter_shown"]
    paid = reqs * x["click_backscatter"] * x["submit_expected"] * TOLL_PRICE if p < 2 else 0.0
    out["D"] = {"cards": (0, 0), "requests_to_bystanders": (0, reqs), "toll_usd": (0, paid)}
    return out


def poisoning(x, policy):
    """E. Share of the victim domain's legitimate first-contact mail that gets challenged
    at a receiver the scammer spoofed to, once two distinct recipients complained."""
    if POLICIES.index(policy) >= 1:  # spoofs aren't attributed to the domain without its DKIM
        return 0.0
    r, m = x["complaint_rate"], round(x["spoofs_per_receiver"])
    p_poisoned = 1 - (1 - r) ** m - m * r * (1 - r) ** (m - 1)
    # Domain signal at 0 takes 12.5 off a new authenticated sender's 62.5, leaving 50 (just
    # accepted). A poisoned sender address takes 10 more (40, challenged). Below 20 there
    # is no upward drift, so the poisoning doesn't heal on its own.
    return p_poisoned * (x["real_addresses"] + (1 - x["real_addresses"]) * x["borderline"])


def summarize(values):
    v = sorted(values)
    q = lambda f: v[min(len(v) - 1, int(f * len(v)))]  # noqa: E731
    return statistics.median(v), q(0.05), q(0.95)


def fmt(n, money=False):
    if abs(n) < 0.5:
        n = 0
    return f"{'-' if n < 0 else ''}{'$' if money else ''}{abs(n):,.0f}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--draws", type=int, default=20000)
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    rng = random.Random(args.seed)
    samples = [draw(rng) for _ in range(args.draws)]

    print(f"Per {N:,} attack messages; median (5th–95th percentile) over {args.draws:,} draws.")
    print("Negative excess means fewer than today (provider suppression also catches today's lures).\n")
    for k, v in POLICY_NAMES.items():
        print(f"- **{k}** {v}")
    print()
    titles = {
        "A": "A. Forged 'your email was rejected, pay here' notices",
        "B": "B. Toll receiver, organic inbound",
        "C": "C. Toll receiver + spoofed backscatter (your domain)",
        "D": "D. Honest receivers + spoofed backscatter (your domain)",
    }
    for s, title in titles.items():
        print(f"### {title}\n")
        print("| Policy | Cards captured: today | With ECONFRI | Excess over today | Payment-request bounces to bystanders: today | With ECONFRI | Paid to the receiver |")
        print("|---|---|---|---|---|---|---|")
        for pol in POLICIES:
            res = [scenarios(x, pol)[s] for x in samples]
            today = summarize([r["cards"][0] for r in res])
            econ = summarize([r["cards"][1] for r in res])
            excess = summarize([r["cards"][1] - r["cards"][0] for r in res])
            reqs0 = summarize([r["requests_to_bystanders"][0] for r in res])
            reqs = summarize([r["requests_to_bystanders"][1] for r in res])
            usd = summarize([r["toll_usd"][1] for r in res])
            cell = lambda t, m=False: f"{fmt(t[0], m)} ({fmt(t[1], m)}–{fmt(t[2], m)})"  # noqa: E731
            print(f"| {pol} | {cell(today)} | {cell(econ)} | {cell(excess)} | {cell(reqs0)} | {cell(reqs)} | {cell(usd, True)} |")
        print()

    print("### E. Reputation poisoning by spoofing your domain\n")
    print("| Policy | Share of your legitimate first contacts challenged at a spoofed-to receiver |")
    print("|---|---|")
    for pol in POLICIES:
        m, lo, hi = summarize([poisoning(x, pol) for x in samples])
        print(f"| {pol} | {m:.1%} ({lo:.1%}–{hi:.1%}) |")
    print()

    print("### Transition: direct payment until the sender's provider supports ECONFRI\n")
    print("Rows: how normal paying from a bounce link has become (grows with receiver adoption).")
    print("Columns: share of senders whose provider has published ECONFRI support, so they pay")
    print("only in its UI, matched to sent mail (P3 rules); the rest pay directly from the link")
    print("(P1 receiver-side rules). Median excess card captures per 1,000,000 attack messages.\n")
    shares = (0.0, 0.25, 0.5, 0.75, 0.9, 1.0)
    print("| Habit normal \\ provider adoption | " + " | ".join(f"{v:.0%}" for v in shares) + " |")
    print("|---|" + "---|" * len(shares))
    for norm in (0.05, 0.25, 0.5, 0.75, 1.0):
        cells = []
        for share in shares:
            tot = []
            for x in samples:
                direct, mediated = scenarios(x, "P1", norm), scenarios(x, "P3")
                tot.append(sum(
                    (1 - share) * (direct[k]["cards"][1] - direct[k]["cards"][0])
                    + share * (mediated[k]["cards"][1] - mediated[k]["cards"][0])
                    for k in direct
                ))
            cells.append(fmt(summarize(tot)[0]))
        print(f"| {norm:.0%} | " + " | ".join(cells) + " |")
    print()

    print("### Card captures, all scenarios, excess over today\n")
    print("| Policy | Excess cards captured | Excess value to scammers |")
    print("|---|---|---|")
    for pol in POLICIES:
        tot = []
        val = []
        for x in samples:
            sc = scenarios(x, pol)
            e = sum(sc[k]["cards"][1] - sc[k]["cards"][0] for k in sc)
            tot.append(e)
            val.append(e * x["card_value"])
        t, v = summarize(tot), summarize(val)
        print(f"| {pol} | {fmt(t[0])} ({fmt(t[1])}–{fmt(t[2])}) | {fmt(v[0], True)} ({fmt(v[1], True)}–{fmt(v[2], True)}) |")


if __name__ == "__main__":
    main()
