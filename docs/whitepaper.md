# Payment-to-Receive: Economic Ingress Control for SMTP

**A whitepaper on reputation-gated micropayments as a structural solution to email spam**

Daniel Bryar, December 2026

---

## Abstract

Email spam persists because the cost of sending a message is externalized to the receiver. Thirty years of technical countermeasures -- from content filters to cryptographic authentication -- have reduced spam's visibility without altering its economics. This paper argues that the only durable solution is to make unsolicited bulk email economically irrational at the protocol level.

We propose a system where every sender begins with a neutral reputation and an authenticated sender sends their first message for free. Subsequent messages are free as long as the sender maintains good standing. Only senders whose behavior triggers negative reputation signals -- spam complaints, content filter hits, bulk sending without engagement -- face an economic gate. The gate imposes a payment denominated in real currency on a convex curve: the worse the reputation, the higher the cost. Payment releases the messages it was quoted for, but it does not buy reputation; declining to pay costs a little. Reputation is earned only through recipient behavior (reads, replies, allowlisting).

Unlike proof-of-work (Hashcash, Penny Black), this system cannot be amortized by specialized hardware or botnets. Unlike sender certification (Goodmail, Bonded Sender), it requires no centralized intermediary. Unlike flat postage, it imposes zero cost on legitimate senders. The payment flows directly to the recipient's domain operator -- a reversal of the economic externality that makes spam profitable.

We present a reference implementation, tested on live mail and on a stablecoin test network, analyze the game theory, and compare with every significant prior attempt.

---

## 1. The Problem: Externalized Cost

### 1.1 The Economics of Spam

Spam is an externality problem. Rao and Reiley (2012) measured the ratio precisely: spammers and spam-advertised merchants collect gross worldwide revenues of approximately $200 million per year, while American firms and consumers bear costs of approximately $20 billion per year. The externality ratio is **100:1**.

This ratio persists because the marginal cost of sending one additional spam message is effectively zero. Botnet infrastructure delivers messages at $0.0001/message or less (Kaspersky, 2012). At these economics, a response rate of one in a million (0.0001%) is sufficient for a spammer to break even (Rao & Reiley, 2012). No content-based filter can sustainably win against an adversary whose marginal cost is zero and whose break-even threshold is one-in-a-million.

### 1.2 Why Authentication Doesn't Solve It

SPF (RFC 7208), DKIM (RFC 6376), and DMARC (RFC 7489) verify that a message came from the domain it claims to come from. They answer the question "who sent this?" but not "does the recipient want this?"

A spammer who registers `cheap-pharma-deals.com`, configures valid SPF records, signs messages with DKIM, and publishes a DMARC policy at `p=reject` will pass all three checks perfectly. Authentication proves provenance, not intent.

### 1.3 Why Content Filtering Is a Treadmill

Content filtering is an adversarial arms race. For every Bayesian classifier deployed, spammers evolve their templates. For every regex pattern, obfuscation techniques emerge. Machine learning classifiers require continuous retraining. The defender must be correct on every message; the attacker needs to succeed only often enough to remain profitable -- and at one-in-a-million, "often enough" is vanishingly rare.

Content filtering is necessary but insufficient. It treats symptoms while the underlying economic incentive remains intact.

---

## 2. Prior Art: What Has Been Tried

### 2.1 Proof-of-Work: Hashcash (Back, 1997)

Hashcash, proposed by Adam Back in 1997 and building on Dwork and Naor's 1992 paper "Pricing via Processing," requires senders to compute a partial SHA-1 hash collision before sending each message. The computation takes roughly one second on contemporary hardware, verifiable in microseconds by the receiver.

**Why it failed:**

1. **Symmetric cost.** A newsletter operator sending to 100,000 legitimate subscribers pays the same per-message cost as a spammer. The protocol cannot distinguish intent.

2. **Hardware acceleration.** SHA-1 is embarrassingly parallel. A modern GPU computes hashes three orders of magnitude faster than a CPU. Purpose-built ASICs (as later demonstrated by Bitcoin mining) achieve six or more orders of magnitude improvement. The difficulty level required to deter GPU-equipped spammers renders the system unusable for legitimate senders on commodity hardware.

3. **Botnet amortization.** Botnets externalize computation to compromised machines. The spammer pays nothing for the CPU cycles consumed. Proof-of-work shifts the cost from the sender to the sender's electricity bill; botnets shift it to the victim's electricity bill. The externality is preserved, not eliminated.

SpamAssassin supported Hashcash verification from version 2.70 but removed support in June 2019 (version 3.4.3). No major email provider ever required it.

### 2.2 Computational Puzzles: Penny Black (Microsoft Research, 2003)

Microsoft's Penny Black project explored requiring senders to solve computational puzzles taking approximately 10 seconds per message. At that rate, a sender could transmit at most 8,000 messages per day. Sending to 25 million recipients would take 8.5 years.

Bill Gates announced at Davos in January 2004 that "two years from now, spam will be solved," citing computational puzzles and digital postage stamps. By 2007, global spam volume had exceeded 10.8 trillion messages. The project was quietly shelved without producing a deployed standard.

Penny Black suffered the same fundamental flaw as Hashcash: it imposed a flat computational cost that could not distinguish between a marketing department sending a product announcement and a botnet sending phishing lures.

### 2.3 Sender Certification: Goodmail CertifiedEmail (2003-2011)

Goodmail Systems raised $40 million to operate a paid certification service. Senders who met technical and business criteria paid approximately $0.0025 per message to have their email cryptographically signed. Receiving ISPs (AOL, Yahoo, Comcast, Verizon) routed certified messages directly to the inbox, bypassing spam filters.

**Why it failed:**

1. **Centralized toll booth.** Goodmail was a single intermediary that ISPs had to adopt. This created a natural monopoly and required industry-wide coordinated adoption.

2. **Perverse incentive.** Receiving ISPs had a financial motivation to make their spam filters *more aggressive* to increase the value of the certified bypass lane -- a conflict of interest the EFF characterized as a "shakedown."

3. **Did not reduce spam.** Certification guaranteed delivery for paying senders but did nothing about the 99.9% of email that was uncertified spam. It created a premium lane while leaving the highway congested.

4. **Payment flowed to the wrong party.** Senders paid Goodmail, who split revenue with ISPs. The *recipient* -- the party actually harmed by spam -- received nothing.

Goodmail shut down on February 8, 2011, after a failed acquisition.

### 2.4 Bond-Based Systems: IronPort Bonded Sender (2003-2005)

IronPort's Bonded Sender Program required senders to post a financial bond that was debited when recipient spam complaints exceeded a threshold. By May 2004, over 28,000 organizations participated, including a partnership with Microsoft for Hotmail.

The bond model was theoretically superior to flat postage. Joseph and Thevaranjan (2008) demonstrated analytically that bond-based systems "take advantage of [email's] interactivity" -- the cost is realized only on rejection, creating a direct link between sender behavior and financial consequence. Under a flat postage model, the cost is realized regardless of whether the message is wanted.

**Why it failed:** The bond was administered by IronPort (later acquired by Cisco, with the program sold to Return Path in 2005). The system required a centralized intermediary to hold bonds and adjudicate complaints. This created the same single-point-of-failure and adoption-coordination problem as Goodmail.

### 2.5 The IETF: draft-kruithof-spam-reducing (2005)

Wilbert Kruithof's 2005 Internet-Draft proposed an SMTP extension where senders deposit funds to request delivery. Accepted emails trigger refunds; rejected messages transfer funds to the service provider. The draft expired without adoption, partly because the micropayment infrastructure it assumed (decentralized accounting servers with cross-provider settlement) did not exist.

### 2.6 Summary of Prior Failures

Every prior attempt at economic friction for email has failed for one of three reasons:

1. **Symmetric cost** (Hashcash, Penny Black, flat postage) -- punishes legitimate volume senders equally.
2. **Centralized intermediary** (Goodmail, Bonded Sender, Kruithof) -- requires industry-wide adoption and creates monopoly risk.
3. **Hardware amortization** (Hashcash, all PoW schemes) -- computational cost can be externalized to botnets or specialized hardware.

---

## 3. The Proposal: Reputation-Gated Payment-to-Receive

### 3.1 Design Principles

1. **First contact is free for authenticated senders, at ordinary volume.** Unknown senders start at neutral reputation (score 50 on a 0-100 scale). The gate uses a trust score that also weighs authentication, so a new sender that passes SPF, DKIM and DMARC scores 62.5 and sends without restriction. A new sender with SPF alone scores about 46. That is below the threshold, but SPF alone can pass for anyone on shared infrastructure, so a receiver charges only senders signed by their own domain's DKIM: an SPF-only sender below 50 is refused with a generic rejection, not offered a price. One that passes neither SPF nor DKIM is refused before scoring. Any system that gates ordinary authenticated first contact will fail to achieve adoption because it breaks a fundamental expectation of email. Volume is different: authentication is cheap, so a new domain could send its first wave free and be abandoned before complaints arrive. Each receiver therefore sets a first-contact allowance that scales with its size: 20 new recipients a day is ordinary at a domain of thousands and a campaign at a business of 45. Public contact addresses such as sales@ don't count, so an introduction to a small business still goes through free, while guessed addresses that don't exist do count. A new sender writing to more than the allowance pays the base price for the rest, like postage on a mailout. At about one sale per 12.5 million spam messages (Kanich et al., 2008), spam earns under 0.00001 USD a message, so a 0.0001 USD price makes a mass campaign lose money, while one cold introduction costs a fraction of a cent, far less than a stamp.

2. **Payment is triggered only by bad behavior.** The gate activates when a sender's reputation drops below 50 as a result of their own actions: spam complaints, content filter hits, bounce rates, lack of engagement.

3. **Payment does not buy reputation.** A payment covers the messages it was quoted for, one recipient's, and each is delivered once. Paying is neutral: the sender's reputation changes only based on what happens after delivery, reads, replies and allowlisting (positive), or spam marks and bounces (negative), and those count against the real sender even for paid mail. Declining to pay is not neutral: a held message that expires unpaid costs the sender a little reputation.

4. **Cost is convex.** The cost function is exponential in the distance below the threshold: `price = max(1 µUSD, B · e^(k(1 − s/T)))`, with base price B = $0.0001, steepness k = 9.21 (ln 10,000) and threshold T = 50. A sender at score 45 pays $0.00025, at score 30 $0.004, at score 10 $0.16, and at score 0 $1.00, which is 10,000 times the base. Below the reject floor (score 5) there is no price at all: the message is refused. Each domain may set its own parameters.

5. **Payment flows to the recipient's domain.** The MX operator receives the payment directly. There is no intermediary, no certification authority, no centralized toll booth.

6. **Each domain is sovereign.** The receiving domain chooses its own threshold, reject floor, cost parameters, and which x402 assets and networks it accepts. Payment is always an x402 token exchange from a wallet, never a card. There is no requirement for global coordination.

### 3.2 The Protocol Flow

The challenge travels in the SMTP reply to the sender's own mail server, never in an email. The flow below is the one built and tested: the receiver decides after DATA, holds a copy, and releases it when paid, so the sender doesn't need to send again. A receiver that decides at RCPT TO can instead give a temporary reply and accept the retry once paid (the Internet-Draft covers both).

```mermaid
sequenceDiagram
    participant S as Sender MTA
    participant R as Receiving MX
    participant P as Payment endpoint<br/>(pay.receiver.example)
    S->>R: MAIL FROM / RCPT TO / DATA
    Note over R: Score the sender (sender, domain,<br/>MTA domain, IP, authentication)
    alt Case A: score >= 50
        R-->>S: 250 OK (delivered)
    else Case B: 5 <= score < 50, signed by the sender's own domain
        Note over R: Hold a copy, keyed by token<br/>= SHA-256(MTA domain | sender | recipient)
        R-->>S: 555 5.7.1 ECONFRI 402 price=0.000252 USD<br/>token=… pay=https://pay.receiver.example/t/…
        Note over S: The sender's server bounces it to the sender,<br/>or its ECONFRI-aware service handles it
        S->>P: GET the link: 402 with x402 terms and the list of held messages
        S->>P: pay by x402 (wallet-signed USDC transfer)
        P-->>S: 200 paid
        P->>R: release the quoted messages
        Note over R: Delivered once. A resend is accepted and dropped.<br/>If delivery fails, the payment is refunded.
    else Case C: score < 5, or not signed by its own domain
        R-->>S: 5xx generic rejection (no price)
    end
```

### 3.3 Why This Cannot Be Amortized

**Not by hardware.** The cost is denominated in currency, not computation. A GPU farm cannot mine dollars. A botnet cannot generate payment tokens. The only way to pay the gate is to transfer real value.

**Not by volume.** The cost is per-message and per-recipient. Sending to 1,000 recipients when gated costs 1,000x the per-message fee. At score 10 ($0.16/message), a campaign to 1,000,000 recipients costs $158,000. The economics of spam -- which depend on near-zero marginal cost -- collapse entirely.

**Not by identity rotation.** A new authenticated identity starts at neutral (50) and sends the first message free. But the spammer gets exactly one free message per identity. After the first message triggers negative feedback, the identity is gated. Creating a million identities yields a million first messages -- but zero sustained campaigns.

### 3.4 Why Legitimate Senders Are Unaffected

A B2B sales representative sending personalized cold outreach:

- Starts at neutral reputation (50). First messages are free.
- Recipients read and reply to relevant emails. Reputation rises above 50.
- Even if some recipients don't engage, the overall trajectory is positive because the outreach is targeted and the engagement rate (5-25% reply rate for quality cold email) far exceeds the threshold for reputation gain.
- The sender never encounters the gate.

A transactional email system (order confirmations, password resets):

- Sends to opted-in recipients who actively engage. Reputation quickly reaches 80+.
- Near-zero spam complaints. The gate never activates.

A marketing newsletter:

- Sends to subscribers who opted in. Engagement signals (opens, clicks) are positive.
- If some subscribers stop engaging, the worst case is a drift toward 50 -- which still means no gate.
- Only if the newsletter generates significant spam complaints does the gate appear, at which point the operator has a signal to fix their list hygiene.

### 3.5 The Cost Asymmetry

This is the core economic argument. The price table with the default parameters:

| Score | Price per message | Per 1,000,000 recipients |
|---|---|---|
| 50 and above | free | free |
| 45 | $0.00025 | $252 |
| 40 | $0.00063 | $631 |
| 30 | $0.0040 | $3,981 |
| 20 | $0.025 | $25,114 |
| 10 | $0.16 | $158,447 |
| 5 (reject floor) | $0.40 | $397,986 |
| below 5 | refused | refused |

The top of the curve is deliberately cheap. A sender whose score has slipped a little pays a fraction of a cent and moves on. The amount is not the barrier there: the barrier is having to stop, pay and retry at all, which a legitimate sender does once and a bulk sender cannot do at scale.

| Actor | Messages/day | Typical score | Cost/day |
|---|---|---|---|
| Newsletter (100K opted-in subscribers) | 100,000 | above 50 | $0 |
| B2B sales rep who slipped to 40 | 50 | 40 | $0.03 |
| Spammer after one filtered message (see 3.6) | 10,000,000 | about 23 | about $150,000 |
| Spammer after one complaint | 10,000,000 | 25 | about $100,000 |
| Spammer after complaints from two recipients | 10,000,000 | below 5 | refused at any price |

A spammer would happily pay $252 per million at score 45. The defence is that a spammer does not stay at 45.

### 3.6 How Fast a Spammer Falls

The price only works if bad behaviour moves the score quickly. Reputation loss is convex: `penalty = base · e^(2(1 − s/100))`, so the same event costs more the lower the score already is. With the base penalties of the reference implementation, starting from a neutral 50:

| Event (base penalty) | After 1 | After 2 | After 3 |
|---|---|---|---|
| Rule hit (5) | 36.4 ($0.0012) | 18.6 ($0.033) | below 5 (refused) |
| Filtered as spam (10) | 22.8 ($0.015) | below 5 (refused) | — |
| Recipient marks as spam (20, at most 25 points) | 25.0 ($0.0099) | below 5 (refused), if from a second recipient | — |
| Recipient blocks sender (50, at most 25 points) | 25.0 ($0.0099) | below 5 (refused), if from a second recipient | — |

Gain, by contrast, is linear and small (+1 delivered, +2 read, +5 replied or allowlisted), and payment adds nothing. A hold that expires unpaid subtracts a little, once per sender and recipient, so a spammer who never pays also falls. A sender who pays to deliver mail that recipients don't want keeps falling down the curve until no price is offered. This is the economic bin: the only way out is mail that people want.

The speed of this fall is the critical tuning parameter of the whole system. Too slow, and a spammer works the cheap end of the curve. Too fast, and one malicious complaint can exclude a legitimate sender. Two rules balance it:

- **A complaint from a person takes at most 25 points.** One recipient can push a new sender down to 25, where the price is about a cent, but not out.
- **Each recipient counts once.** Repeat complaints from the same recipient about the same sender change nothing. A spammer mails many people, so complaints from a second recipient arrive quickly and finish the job. A legitimate sender with one unhappy recipient pays a cent until good outcomes lift the score again.

Filtering by the receiving system is not capped: it is not one person's opinion. All of these values are per-domain configuration, and weighting complaints by the complainer's own history is a later refinement (see the [design status](design/STATUS.md)).

This is not a bug -- it is the entire point. Economic friction that scales with volume and inversely with engagement is the precise mechanism that distinguishes spam from legitimate email.

---

## 4. Game Theory

### 4.1 The Spammer's Decision Tree

A rational spammer faces the following:

1. **Option A: New identity, free first message.** This works exactly once. If the spammer needs N successful deliveries and creates N identities, they get N first messages. But each identity's second message requires payment at score <50 (because the first message generated negative feedback). The marginal cost of the (N+1)th message is no longer zero -- it is the cost of creating a new identity *and* burning the free first message with no follow-up. The ROI calculation now includes identity creation cost per message, which at scale approaches the same economics as the payment gate.

2. **Option B: Pay through the gate.** For a campaign with a one-in-a-million success rate, the spammer needs about 1,000,000 messages per response. At score 45 that costs $252 per response, which a spammer could afford. But the spammer cannot stay at 45: the first batch is filtered or reported, and the score falls (section 3.6). At score 23 the same response costs about $15,000; at score 10, $158,000. One recipient complaint puts the identity below the reject floor, where no price is offered. Paying does not slow the fall, because payment never raises the score.

3. **Option C: Move to softer targets.** Domains that don't implement reputation gating remain available at near-zero cost. This is the rational choice, and it creates a network effect: as more domains adopt gating, the pool of soft targets shrinks, and the system's value increases for each participating domain.

### 4.2 The Recipient's Incentive

The recipient's domain operator receives payment directly from gated senders. This creates a positive incentive to deploy the system: it converts a cost center (spam filtering) into a modest revenue stream. Critically, the incentive aligns with the goal -- the operator is paid *because* they are blocking spam, not *despite* it.

### 4.3 Nash Equilibrium

In the steady state:

- Spammers send one free message per identity and don't pay the gate (rational if cost > expected revenue per message)
- Legitimate senders maintain reputation above the gate threshold through normal engagement
- Domain operators collect payment from the occasional gated sender who values delivery enough to pay (e.g., a sales team whose reputation temporarily dipped)
- The volume of gated-and-paid messages is tiny compared to total email volume, but each one represents a genuine economic signal

This is stable. No party has an incentive to deviate.

---

## 5. Comparison with HTTP 402

HTTP/1.1 (RFC 2616, 1999) reserved status code 402 for "Payment Required" but never defined its semantics. For a quarter of a century it went unused, because there was no practical way to pay a fraction of a cent over the web. That has changed: the open x402 protocol defines how a client pays a 402 response with a stablecoin, settling in seconds for a fraction of a cent, with no account or card network. The payment endpoint in this proposal is an x402 endpoint.

SMTP's situation is different: rejection replies, temporary or permanent, that carry human-readable text and URLs already exist and are widely deployed, and the sender's own server returns that text to the sender in a bounce. Google, Microsoft, and Yahoo routinely embed URLs in SMTP rejection messages pointing to postmaster documentation and appeal forms. The payment gate reuses this exact mechanism -- the only novel element is that the URL leads to a payment endpoint rather than a troubleshooting page.

The SMTP payment gate is, in effect, the realization of HTTP 402's original vision -- but in a protocol where the economics are more severe (the externality ratio is 100:1) and the mechanism more natural (rejecting with an explanation is a standard SMTP operation).

---

## 6. Implementation

A reference implementation is available at `github.com/nexustech-au/cloud-smtp` under the Apache 2.0 license. It is written in Rust and runs on Cloudflare Workers behind Cloudflare Email Routing, so a domain needs no mail server of its own to deploy it:

- **Filter Worker**: receives each inbound message from Email Routing, reads Cloudflare's authentication results (SPF, DKIM, DMARC and the client IP), greylists unknown senders, scores the sender, and delivers, challenges or rejects. Delivered mail is forwarded to another MTA or handed to an API, per domain. A domain can run in shadow mode first, where everything is delivered and the would-be verdict is only recorded.
- **Payment Worker**: answers `402 Payment Required` in x402 version 2 for each token, with USDC on Base as the first rail, settled through public x402 facilitators with failover between them. A browser gets a page that pays from the person's own wallet; a sending service pays in a request signed with a key it publishes in DNS. A Durable Object per token makes holding, quoting and paying atomic, and paid messages are released through a queue.
- **Reference sending agent**: a small ECONFRI-aware sending service that signs its mail, reads the 402 in the SMTP reply, matches it to its own queued message, asks its user, and pays.
- **Core library**: pure Rust with no I/O (scoring, pricing, tokens, x402, signatures and authentication parsing), so the same logic can sit behind a conventional SMTP listener.

### 6.1 The Email Routing Profile

Email Routing decides after DATA rather than at RCPT TO, so the reference implementation uses the hold-and-release form of section 3.2:

- Every challenge is a permanent rejection whose text carries the price, token and payment link, for example `555 5.7.1 ECONFRI 402 price=0.000252 USD token=… pay=https://pay.example.org/t/…`. There is no other channel: no payment request is ever sent by email.
- A copy is held, 72 hours by default and never more than 7 days. Several messages from the same sender to the same recipient wait under one token; the payment page lists them, and a payment covers exactly the messages it was quoted for.
- Payment releases the held copies without a resend. Because the original sender's signature can't survive being sent again, the released copy comes from the recipient's own domain ("Alice via example.org"), with the original sender in Reply-To and the body unchanged.
- A paid message that can't be delivered is refunded to the wallet that paid, after a refund window of a few days, the same way card refunds take days: the delay leaves room to deliver instead and to stop abuse. No refund is ever claimed or announced by email.
- Temporary failures (`421`) are used only for greylisting, rate limits and internal errors.

### 6.2 Validation So Far

Each claim in this paper is a hypothesis with a test and a pass mark. Results to December 2026, on live mail and on the Base Sepolia test network (no real money):

- **The 402 reaches the sender.** Gmail and Postfix keep the full reply in their bounces. A Microsoft 365 tenant behind a filtering gateway keeps it in the SMTP transcript, but shortens the summary line and rewrites the payment link through its link scanner. So a person can't rely on checking the link's domain in a bounce: the page itself, served from the recipient's domain and never asking for a card, is the check that holds, and software must read the token from the `token=` field.
- **A person can pay from the bounce, and the message arrives once.** Paid from a browser wallet; released 5.5 seconds after payment and in the mailbox about 15 seconds after the click.
- **A sending service pays only for its own mail.** The reference agent paid in a signed request, refused forged challenges, backscatter for mail it never sent, and links on look-alike hosts, and the receiver refused unsigned payment for its domain. The test also exposed a defect, since fixed: a resend that arrived before release removed a paid copy.
- **Spoofing a domain through its own SPF gets no 402** and doesn't touch that domain's reputation.
- **Payment at microtransaction scale works,** at 0.0003 to 0.014 USDC. The facilitator paid the network fee, so payers needed no other currency. One public facilitator ran out of funds for fees during the tests, so a receiver must not depend on a single facilitator. Who pays settlement fees at volume, on a main network, is still to be measured.
- **Legitimate mail stays free:** a two-week shadow period on a real domain is under way.

## 7. Deployment Path

How fast domains and mail providers adopt ECONFRI can't be predicted, so the path is designed to be safe at any speed. It must not create yet another channel for fraud along the way (Section 8 and the abuse model in the repository).

### 7.1 Stage 0: Pilots

Any domain can deploy cloud-smtp today, behind Cloudflare Email Routing or as its own MX, with no coordination. Challenged senders see the 402 in their bounce with a link on the recipient's domain, and can pay from their own wallet by x402. There are no card payments at any stage, so a page that asks for a card is fake. Receivers issue a challenge only to senders authenticated by SPF and the domain's own DKIM, and charge at most $1.

Direct payment from a bounce link carries one risk that can be reduced but not removed: it teaches people to sign payments from links, and a look-alike page can collect a signature. Pilots therefore keep it narrow. The only genuine request is a single USDC transfer up to the cap, never a token approval; the receiver publishes its payee address in DNS under its own domain, so wallets and services can check it; each domain can switch direct payment off; and reports of captured signatures are a trigger for retiring it (7.4).

### 7.2 Stage 1: The Sender Side

Before ECONFRI is promoted for wide deployment, the sending side is built into at least one open-source MTA or mail provider. That side publishes a payment key, matches each bounce to a message it actually sent, and shows the request in its own interface. Receivers should not be pushed ahead of sender-side support.

### 7.3 Stage 2: Wider Deployment

Each mail provider switches its users to matched payment when it publishes its key: a policy record (`v=ECONFRI1` at `_econfri.<domain>`) and an Ed25519 key that signs its payment requests. From then on, a pay page for that provider's mail is fake by definition. Customers who send under their own domain through the provider delegate to the provider's policy with a DNS alias. The switch happens provider by provider, not on a global date.

### 7.4 Stage 3: Standardization

An Internet-Draft proposing the `ECONFRI` SMTP extension accompanies this whitepaper. Direct payment from a bounce link belongs only to that Experimental draft, and a later revision removes it. Forged ECONFRI-style lures, or captured payment signatures, appearing in the wild would bring that forward.

### 7.5 Reputation Federation (Future)

Domains could optionally share reputation signals, creating a distributed reputation network without a central authority. The protocol for this is not yet specified, but the data model supports it (composite scores keyed on MTA domain + sender domain).

---

## 8. Objections and Responses

### "This is a paywall on email."

No. First contact from an authenticated sender is free at ordinary volume; only a new sender writing to many recipients at once pays, at postage rates for a fraction of a cent. Payment is triggered only by the sender's own bad behavior. A sender who sends wanted email never encounters the gate. This is closer to a traffic fine than a toll booth -- you only pay if you break the rules.

### "Spammers will just create infinite identities."

Each identity gets one free message. Creating N identities to send N messages has a cost (domain registration, DNS setup, DKIM key generation). This cost is non-zero and grows linearly with volume. More importantly, each identity's first message that generates negative feedback gates all subsequent messages from that identity. The spammer gets one shot per identity, not a sustained campaign.

### "This favors rich senders."

A legitimate sender who has slipped below the threshold pays a fraction of a cent: $0.00025 at score 45, $0.004 at score 30. For B2B outreach at score 30 and an industry-average 0.22% conversion rate, that is about $1.81 per closed deal. The convex curve is designed so that the first tier of friction is negligible for anyone with a genuine reason to send, while the lower tiers are prohibitive for bulk abuse. Until recently even a sub-cent payment cost more to process than it was worth; stablecoin settlement through x402 removes that obstacle.

### "What about mailing lists and forwarded email?"

Mailing lists send to opted-in subscribers who engage. Their reputation stays above 50. Forwarded email preserves the original sender's authentication (with ARC, RFC 8617); the forwarder's reputation is not affected.

### "This breaks SMTP universality."

SMTP universality was already broken. Major providers reject email based on IP reputation, DNSBL presence, content heuristics, and proprietary sender scores. Google alone blocks billions of messages per day based on opaque criteria. This system makes the criteria transparent and the remedy actionable: pay the stated cost and your message will be evaluated on its merits.

### "What if I pay and my message still isn't delivered?"

Then you get your money back, to the wallet that paid, without asking. Every paid message ends either delivered or refunded, never both and never neither. The receiver keeps trying to deliver for a day, then schedules the refund; the refund pays out after a short window, the way card refunds take a few days, which leaves room to deliver instead and to stop anyone gaming refunds. There is no refund form and no refund email: a message telling you to claim an ECONFRI refund is fake.

### "Scammers will send fake 'pay to deliver your email' notices."

They already send fake bounces, and small-payment lures work: the FBI logged more than 60,000 complaints in 2024 about texts demanding a few dollars in "unpaid tolls". ECONFRI doesn't create that channel, but it could make the lure look normal, so the protocol is built to keep every genuine request distinguishable from a forged one:

- **A receiver never emails a payment request.** The challenge exists only in the SMTP reply to the sender's own mail server. Any email claiming to be an ECONFRI bill is fake.
- **Recipients never pay.** "A message for you is held pending a fee" is always fraud.
- **Challenges go only to authenticated senders.** The receiver needs SPF and the sending domain's own DKIM signature. SPF alone can pass for anyone on shared infrastructure, so this stops a forged return address from receiving a real payment request. The same rule stops spoofers from dragging a domain's reputation down.
- **Payment moves into your own email provider.** In the early days, the bounce carries a link on the domain you wrote to, and you can pay there from your own wallet by x402. ECONFRI never takes cards, so a page asking for a card number is always fake. Once your provider supports ECONFRI, it matches the bounce to a message you actually sent and shows the request in its own interface; from then on, a page asking you to pay for that provider's mail is fake. Backscatter and forged notices never match a sent message, so a supporting provider never shows them as payable.
- **There is a hard ceiling of $1.** A request for more is fake by definition.
- **A genuine page asks for one thing only:** a USDC transfer up to that ceiling, to the payee its domain publishes. A request to approve token spending is fake.
- **A paying agent recomputes the token** from the message in its own queue. It pays only for mail it actually sent, never for a request that arrived as an email.

A harder case is a toll receiver: a domain, malicious or hijacked, that challenges everyone, so that real bounces from real providers carry its payment requests. We modelled it alongside forged notices, spoofed backscatter and reputation poisoning. If paying from a bounce link became a habit, a toll domain's page would be the expected place to pay, and it could harvest around 200,000 cards per million messages. Two rules remove that at every stage of adoption: the genuine flow never asks anyone to type a card number into a page (early on, you pay from your own wallet), and once your provider supports ECONFRI it shows only requests it has matched to mail you sent. With both in place, the excess over today's fraud falls to roughly 10,000, from people clicking out of habit. The $1 ceiling and payers' spending limits bound what a toll domain can collect. Moving to wallets doesn't remove phishing, it changes its target: a look-alike page can ask a wallet to sign. That is why direct payment is narrowed in the pilots and retired as providers take over payment (Section 7). Measured validation is ongoing (6.2).

---

## 9. Conclusion

Every prior attempt to impose economic friction on email has failed because it either punished legitimate senders equally (proof-of-work, flat postage), required a centralized intermediary (Goodmail, Bonded Sender), or could be amortized by specialized hardware (all PoW schemes).

Payment-to-receive solves all three:

- **Asymmetric cost.** Zero for senders with good reputation. Convex for senders with bad reputation. Legitimate volume senders are never affected.
- **Decentralized.** Each domain is sovereign. No intermediary, no certification authority, no coordination required.
- **Cannot be amortized.** The cost is denominated in currency, not computation. GPUs and botnets cannot generate payment.

The system is compatible with existing SMTP infrastructure, deployable today on a per-domain basis without coordination, and economically aligned so that the party harmed by spam (the recipient's domain) is the party that receives payment.

Spam is not a technical problem. It is an economic problem. This paper proposes an economic solution.

---

## References

1. Back, A. (1997). "Hashcash." Announced on the cypherpunks mailing list, May 1997. Technical paper: "Hashcash -- A Denial of Service Counter-Measure" (2002).

2. Dwork, C. and Naor, M. (1992). "Pricing via Processing or Combatting Junk Mail." CRYPTO '92, Lecture Notes in Computer Science, vol. 740, pp. 139-147, Springer.

3. Joseph, K. and Thevaranjan, A. (2008). "Investigating pricing solutions to combat spam: Postage stamp and bonded senders." Journal of Interactive Marketing, Vol. 22, No. 1, pp. 21-35.

4. Rao, J.M. and Reiley, D.H. (2012). "The Economics of Spam." Journal of Economic Perspectives, Vol. 26, No. 3, pp. 87-110.

5. Klensin, J. (2008). "Simple Mail Transfer Protocol." RFC 5321.

6. Crocker, D., Hansen, T., and Kucherawy, M. (2011). "DomainKeys Identified Mail (DKIM) Signatures." RFC 6376.

7. Kitterman, S. (2014). "Sender Policy Framework (SPF) for Authorizing Use of Domains in Email, Version 1." RFC 7208.

8. Kucherawy, M. and Zwicky, E. (2015). "Domain-based Message Authentication, Reporting, and Conformance (DMARC)." RFC 7489.

9. Vaudreuil, G. (2003). "Enhanced Mail System Status Codes." RFC 3463.

10. Kruithof, W. (2005). "Spam reducing protocol." Internet-Draft draft-kruithof-spam-reducing-03.

11. Malamud, C. (2004). "A No Soliciting Simple Mail Transfer Protocol (SMTP) Service Extension." RFC 3865.

12. Fielding, R. et al. (1999). "Hypertext Transfer Protocol -- HTTP/1.1." RFC 2616.

13. Fielding, R., Nottingham, M., and Reschke, J. (2022). "HTTP Semantics." RFC 9110.
