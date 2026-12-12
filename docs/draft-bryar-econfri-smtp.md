---
title: "Economic Friction Extension for SMTP (ECONFRI)"
abbrev: "ECONFRI"
docname: draft-bryar-econfri-smtp-00
category: exp
submissiontype: IETF
ipr: trust200902
date: 2026-12-07
keyword:
  - SMTP
  - spam
  - reputation
  - payment
  - x402
stand_alone: yes
pi: [toc, sortrefs, symrefs]

author:
  - name: Daniel Bryar
    org: Independent
    email: dbryar@gmail.com
    uri: https://github.com/nexustech-au/cloud-smtp

normative:
  RFC3463:
  RFC3834:
  RFC5248:
  RFC5321:
  RFC6376:
  RFC7208:
  RFC7489:
  RFC7515:
  RFC8032:
  RFC8037:
  RFC8552:
  RFC9110:
  RFC9421:
  X402:
    title: "x402: An open protocol for internet-native payments"
    author:
      - org: x402 Foundation
    target: https://www.x402.org/
  EIP3009:
    title: "EIP-3009: Transfer With Authorization"
    author:
      - org: Ethereum Improvement Proposals
    target: https://eips.ethereum.org/EIPS/eip-3009
  CAIP2:
    title: "CAIP-2: Blockchain ID Specification"
    author:
      - org: Chain Agnostic Improvement Proposals
    target: https://chainagnostic.org/CAIPs/caip-2

informative:
  RFC1870:
  RFC2920:
  RFC3207:
  RFC6152:
  RFC7636:
  RFC7942:
  RFC8617:
  HASHCASH:
    title: "Hashcash - A Denial of Service Counter-Measure"
    author:
      - ins: A. Back
        name: Adam Back
    date: 2002-08
    target: http://www.hashcash.org/hashcash.pdf
  GOODMAIL:
    title: "Goodmail Systems to Shut Down This Month"
    author:
      - org: DMNews
    date: 2011-02
  KANICH2008:
    title: "Spamalytics: An Empirical Analysis of Spam Marketing Conversion"
    author:
      - ins: C. Kanich
      - ins: C. Kreibich
      - ins: K. Levchenko
      - ins: B. Enright
      - ins: G. M. Voelker
      - ins: V. Paxson
      - ins: S. Savage
    date: 2008
    seriesinfo:
      "Proceedings of the 15th ACM Conference on Computer and Communications Security (CCS)": ""
  RAO2012:
    title: "The Economics of Spam"
    author:
      - ins: J. M. Rao
      - ins: D. H. Reiley
    date: 2012
    seriesinfo:
      "Journal of Economic Perspectives": "Vol. 26, No. 3, pp. 87-110"
  DWORK1992:
    title: "Pricing via Processing or Combatting Junk Mail"
    author:
      - ins: C. Dwork
      - ins: M. Naor
    date: 1992
    seriesinfo:
      "CRYPTO '92, Lecture Notes in Computer Science": "vol. 740, pp. 139-147"

--- abstract

This document defines an extension to the Simple Mail Transfer Protocol (SMTP) that enables a receiving Mail Transfer Agent (MTA) to advertise support for reputation-gated economic challenges. When a sender's computed reputation falls below a domain-configured threshold, the receiving MTA MAY reply with a machine-readable payment challenge: either a temporary rejection at RCPT TO, after which a paid retry is accepted, or a rejection after DATA while the receiver holds a copy of the message and releases it once paid.  Payment is an x402 token exchange from a wallet, made by the sending service in a signed request or, transitionally, by a person.

The extension introduces the ESMTP service keyword "ECONFRI" (Economic Friction), a structured challenge text carried in SMTP rejection replies, a payment request signed by the receiver and bound to the challenge, DNS records with which a receiving domain publishes its price limits and signing keys and a sending service declares that it pays for its own mail, and a token-based payment and release mechanism.

--- middle

# Introduction {#introduction}

The Simple Mail Transfer Protocol {{RFC5321}} provides no mechanism for a receiving MTA to impose economic cost on message submission. The cost of sending email is borne almost entirely by the receiver in the form of filtering infrastructure, storage, and human attention.  Rao and Reiley {{RAO2012}} measured this externality at a ratio of approximately 100:1 (social cost to spammer revenue).

That revenue is very small per message.  A measurement of a large spam campaign {{KANICH2008}} found about one sale per 12.5 million messages, at about 100 USD per sale: under 0.00001 USD per message.  Mass campaigns are viable only because sending is almost free.  A price of 0.0001 USD per message ({{cost-function-reference}}) makes each message cost more than it earns, while a person or business writing to someone new pays a small fraction of a cent, far less than the postage on a letter.

Prior attempts to address this asymmetry through computational proof-of-work {{DWORK1992}} {{HASHCASH}} failed because the cost could be amortized by specialized hardware and botnets.  Sender certification services {{GOODMAIL}} failed because they required a centralized intermediary.  Flat per-message postage proposals failed because they imposed symmetric cost on legitimate and abusive senders alike.

This document specifies an SMTP extension that enables receiving MTAs to issue economic challenges to senders whose computed reputation falls below a locally configured threshold.  The extension is designed so that:

1. Unknown senders that authenticate as their own domain are not challenged for first contact at low volume; one that writes to many new recipients pays a small price for the rest, as a mailout pays postage ({{first-contact-allowance}});
1. The cost of a challenge is determined by the receiving domain's local policy and the sender's reputation;
1. Payment delivers exactly the messages it was quoted for, each once, and does not raise the sender's reputation;
1. No centralized intermediary is required;
1. The extension is backward-compatible with MTAs that do not implement it.
{: type="(%c)"}

# Conventions and Definitions {#conventions-and-definitions}

{::boilerplate bcp14-tagged}

The following terms are used in this document:

Reputation Score
: A numeric value in the range \[0, 100\] representing the receiving MTA's assessment of a sender's trustworthiness.  The initial score for an unknown sender MUST be 50 (neutral).  The score compared with the gate threshold MAY also weigh the authentication of the message ({{score-computation}}).

Gate Threshold
: The reputation score below which economic challenges are issued.  The default value is 50.

Reject Floor
: The reputation score below which messages are rejected without offering a payment challenge.  The default value is 5.

Challenge
: An SMTP rejection reply carrying the challenge text defined in {{challenge-text}}: the price, the payment token and a URI where payment may be submitted.

Payment Token
: A cryptographic token binding a specific (MTA domain, sender address, recipient address) tuple to a payment obligation.  Several challenged messages from the same sender to the same recipient share one token.

Held Message
: In the hold-and-release profile ({{hold-and-release-profile}}), a copy of a challenged message kept by the receiving MTA until it is paid for or expires.

Quote
: The set of held messages, each with its price, that the payment endpoint offers for payment at a given moment, and the total of their prices.

MTA Domain
: The organizational domain of the valid DKIM signature that authenticates the message for the envelope sender's organization ({{token-binding}}).

ECONFRI
: The ESMTP service extension keyword defined by this document.  Pronounced "ee-con-free."

# ESMTP Extension {#esmtp-extension}

## Extension Advertisement {#extension-advertisement}

An SMTP server that implements this extension MUST advertise it in the response to the EHLO command:

~~~
250-ECONFRI
~~~

The keyword MUST NOT be advertised if the server does not implement reputation scoring and payment challenge capabilities.

The keyword MAY be followed by optional parameters:

~~~
250-ECONFRI threshold=50 floor=5
~~~

Parameters:

threshold
: The reputation score below which challenges are issued.  If omitted, the default is 50.

floor
: The reputation score below which messages are rejected without a challenge.  If omitted, the default is 5.

These parameters are advisory.  The receiving MTA MAY apply different thresholds based on local policy.

## Extension Behavior {#extension-behavior}

When ECONFRI is advertised, the receiving MTA MAY challenge senders whose reputation falls below the gate threshold, using one of two profiles:

* Temporary profile ({{temporary-profile}}): a temporary rejection at RCPT TO; once paid, the sender's retry is accepted.

* Hold-and-release profile ({{hold-and-release-profile}}): a rejection after DATA, for receivers that decide only once they have the message; the receiver holds a copy and delivers it when paid, so the sender need not send again.

The extension does not modify the behavior of EHLO, MAIL FROM, DATA, or any other SMTP command.

An MTA that can extend its EHLO response and does not advertise ECONFRI MUST NOT issue challenge replies in the format defined by this document.  A receiver behind a hosted MX that does not let it change the EHLO response MAY issue challenges without advertising the keyword; the challenge text ({{challenge-text}}) is self-identifying.  Any receiving domain, with or without the keyword, SHOULD publish a receiver policy record ({{receiver-policy-record}}), which tells a sender before it sends that the domain may challenge, and at what price at most.

A sending MTA that does not understand ECONFRI treats a challenge as an ordinary rejection: it retries a temporary one according to its queue policy, and returns a permanent one to the sender in a delivery status notification.  This provides backward compatibility ({{backward-compatibility}}).

# Reputation Model {#reputation-model}

## Score Computation {#score-computation}

The specific algorithm for computing reputation scores is a matter of local policy and is not specified by this document. However, compliant implementations MUST satisfy the following constraints:

1. The reputation of an unknown sender (no prior history) MUST be 50.
1. Scores MUST be in the range \[0, 100\].
1. The gate threshold MUST NOT be set above 50, and a message from an unknown sender that passes SPF {{RFC7208}} and carries a valid DKIM {{RFC6376}} signature from its envelope sender's organization MUST NOT be challenged while the sender is within the receiver's first-contact allowance ({{first-contact-allowance}}).  A score that weighs authentication may place a sender with weaker authentication below the threshold; such a sender cannot be challenged ({{payment-request-fraud}} (c)) and receives a rejection without a challenge instead.
1. Reputation MUST NOT increase as a result of payment.  It changes only with post-delivery outcomes, which count against the real sender for paid messages too.  A receiver MAY lower the reputation of a sender whose challenged messages expire unpaid, by a small amount once per token.
{: type="(%c)"}

## Recommended Signals {#recommended-signals}

This document RECOMMENDS that reputation scores incorporate the following signals:

* IP address history (connection patterns, DNSBL presence)
* Sending domain history (SPF/DKIM/DMARC compliance, historical complaint rates)
* DKIM key fingerprint continuity
* Per-sender-address engagement history
* Recipient feedback (spam complaints, allowlisting)

## Reputation Decay {#reputation-decay}

Scores SHOULD decay toward 50 (neutral) over time for dormant identities.  The decay rate is a matter of local policy.  This document RECOMMENDS an exponential decay with a half-life of no less than 30 days and no more than 180 days.

Scores at or below 20 SHOULD NOT decay upward.  This prevents confirmed bad actors from rehabilitating through inactivity.

## Reputation Binding {#reputation-binding}

Reputation SHOULD be bound to the most durable available identifier.  In order of preference:

1. DKIM public key fingerprint (the SHA-256 hash of the public key published in DNS for the signing selector)
1. DKIM signing domain (the d= tag)
1. Envelope sender domain
1. Envelope sender address
1. Connecting IP address
{: type="%d."}

A sending entity that rotates its DKIM key SHOULD expect its reputation to reset to neutral for the new key.

Reputation MUST NOT be attributed to a domain, or to an address within it, unless the message carries a valid DKIM signature from a domain in the same organization.  SPF alone does not identify a domain's own mail: any customer of shared infrastructure that a domain's SPF record authorizes can pass SPF for that domain.  Mail authenticated by SPF alone is attributed to the envelope address qualified by the connecting network, and to the network.  Without this rule an attacker can spoof a domain into a low score, and the domain's legitimate users are then challenged ({{toll-receivers-and-bounce-amplification}}).

## First-Contact Allowance {#first-contact-allowance}

Authentication is cheap: a new domain with valid SPF and DKIM can be set up for a few dollars.  If every unknown authenticated sender were free, a campaign could rotate through new domains and send each one's first wave free, abandoning it before complaints accumulate.  A receiver therefore limits free first contact by volume.

The first-contact allowance is a number of distinct recipients at the receiving domain and a period.  An unknown sender (keyed by the MTA domain of {{token-binding}}, which a campaign cannot vary per message without new domains) is not challenged for messages to its first recipients within the allowance.  Beyond it, the receiver MAY challenge it at the base price, the price at the gate threshold ({{cost-function-reference}}); it MUST NOT charge an unknown sender more than that.  Once the sender has history, its reputation ({{score-computation}}) decides instead.

The allowance SHOULD scale with the size of the receiving domain.  Writing to 20 new people is ordinary at a domain of thousands of mailboxes and is a campaign at a business of 45.  A receiver SHOULD compute it as a share of its mailboxes, with a floor and a ceiling:

~~~
allowance = min(ceiling, max(floor, ceil(share * mailboxes)))
~~~

The share, floor and ceiling are local policy; receivers SHOULD set them from their own measurement of first-contact volume from senders later found to be legitimate.

Messages to addresses the receiving domain publishes for first contact (for example "sales@" or "info@", or addresses listed on its web site) SHOULD NOT count toward the allowance: they are how an introduction should reach a small organization.  Messages to addresses that do not exist MUST count, so that guessing addresses exhausts the allowance quickly.

A receiver SHOULD publish its floor in its receiver policy record ({{receiver-policy-record}}) as a guaranteed minimum, so that a sending provider can tell a receiver applying its allowance from one charging authenticated first contact unfairly ({{toll-receivers-and-bounce-amplification}}).  It does not publish the computed allowance, which would reveal the approximate number of its mailboxes.

## Established Correspondence {#established-correspondence}

A reply is never charged.  A receiving MTA MUST NOT challenge a message from a sender with which its recipient has an established correspondence: the recipient has written to that sender address, or replied to a message from it, within a period of local policy (RECOMMENDED: at least 12 months).  Such a message is still subject to the receiver's other policies, but it is never offered a payment challenge.  A receiver that challenges a reply is charging for a conversation its own user started or continued, which is tolling ({{toll-receivers-and-bounce-amplification}}).

The exemption applies only to a sender whose reputation can be attributed to its domain ({{reputation-binding}}): the message carries a valid DKIM signature from a domain in the sender's organization.  Otherwise anyone could claim a correspondent's address and pass without a challenge.

A reply within a thread is exempt even before a correspondence is established.  A receiving MTA MUST NOT challenge a message from a DKIM-authenticated sender whose In-Reply-To or References field names a message the recipient sent to that sender address within a period of local policy (RECOMMENDED: at least 30 days).  This covers a recipient that answered the sender automatically, for example an agent's acknowledgement: the sender's reply in that thread is not charged, but the automatic answer does not by itself establish a correspondence, so it cannot be used to buy unchallenged delivery for later, unrelated mail.  A message that names no such message is treated as new contact.

A receiver learns of correspondence from its own users' mail: the mail store or submission service behind the receiving domain records the external addresses its users write to and reply to, and passes them to the receiving MTA.  A receiver that cannot see its users' outgoing mail SHOULD NOT enforce challenges on mailboxes whose users send mail.

# Challenge Response Format {#challenge-response-format}

## Challenge Text {#challenge-text}

A challenge is carried in the text of an SMTP rejection reply, after the reply code and enhanced status code:

~~~
ECONFRI 402 price=<amount> <currency> token=<token> pay=<uri>
~~~

amount
: The total price of the quote ({{payment-endpoint}}), as a decimal number with no thousands separator, e.g. "0.000252".

currency
: The unit of the amount, e.g. "USD".

token
: The payment token ({{token-generation}}), as 64 lowercase hexadecimal digits.

uri
: The challenge URI ({{challenge-uri}}).

The fields MUST appear in this order and the challenge text SHOULD come first in the reply text, so that it survives when a sending system shortens a long reply.  The whole reply line MUST NOT exceed 512 octets {{RFC5321}}.  A receiving platform may add its own text before or after the challenge; parsers MUST locate "ECONFRI 402" anywhere in the reply and read the fields from there.

A receiver that signs its payment requests ({{signed-payment-request}}) appends one more field:

~~~
c=<code-challenge>
~~~

code-challenge: The SHA-256 of a code verifier, base64url-encoded without padding (43 characters), as in PKCE {{RFC7636}}. The code verifier is 32 random octets the receiver generates for this challenge and keeps.  It appears only in the signed payment request ({{signed-payment-request}}), never in the reply.

The code challenge ties a payment request to this SMTP transaction: only the party that wrote the reply can later produce a verifier that hashes to it, and only the sender's side (its MTA, and the delivery status notification it generates) has seen the reply.

Sending systems may reformat the reply when they report it to a person: filtering gateways have been observed to shorten the summary line of a delivery status notification and to rewrite URIs through their own link scanners ({{implementation-status}}).  The "token" field is therefore authoritative: software MUST take the token from it, not from the URI, and a person cannot rely on checking the URI's host in a bounce ({{payment-request-fraud}} (d)).

## Temporary Profile {#temporary-profile}

A receiving MTA that decides at RCPT TO responds to a sender whose reputation is below the gate threshold but above the reject floor with:

~~~
450 4.7.30 ECONFRI 402 price=<amount> <currency> token=<token>
    pay=<uri>
~~~

(shown on two lines here; it is one line in the protocol).  The message is not held.  Once paid, the sender's retry of the same transaction is accepted ({{acceptance-after-payment}}).

## Hold-and-Release Profile {#hold-and-release-profile}

A receiving MTA that decides only after DATA (for example, one that scores the message content) responds with a permanent rejection carrying the challenge text:

~~~
554 5.7.30 ECONFRI 402 price=<amount> <currency> token=<token>
    pay=<uri>
~~~

and keeps a copy of the message (a held message).  A receiving platform that imposes its own reply code MAY use it, provided the reply is permanent and carries the challenge text.  The sending MTA returns the rejection to its sender in a delivery status notification, or an ECONFRI-aware sending service handles it directly ({{payment-by-the-sending-service}}).

When the token is paid, the receiving MTA delivers the held messages in the paid quote without a resend ({{settlement-and-release}}).  A resend of a message that has been released is accepted and discarded, identified by its Message-ID, so that it is not delivered twice.  Held messages that are not paid expire ({{expiry}}).

## Rejection Without Challenge {#rejection-without-challenge}

When a sender's reputation is below the reject floor, or when a challenge may not be issued ({{payment-request-fraud}} (c)), the receiving MTA SHOULD respond with:

~~~
450 4.7.31
~~~

in the temporary profile, or with its generic permanent rejection in the hold-and-release profile.  No challenge text is provided.  The enhanced status code 4.7.31 (see {{enhanced-status-codes}}) indicates that the sender's reputation is too low for a challenge to be offered.

In the temporary profile, the use of 450 rather than 550 is deliberate: a permanent rejection would reveal whether the recipient address exists.  In the hold-and-release profile, the generic rejection MUST be the same for unknown recipients, for senders below the floor and for unauthenticated senders, for the same reason ({{mailbox-existence-oracles}}).

## Acceptance After Payment {#acceptance-after-payment}

In the temporary profile, when a sender retries RCPT TO after satisfying a payment challenge, the receiving MTA SHOULD respond with:

~~~
250 2.7.30 OK
~~~

The enhanced status code 2.7.30 indicates that the challenge was satisfied and the recipient is accepted for this transaction.

# Payment Verification Flow {#payment-verification-flow}

## Challenge URI {#challenge-uri}

The challenge URI MUST use the HTTPS scheme and MUST identify the payment token, in its path or in a query parameter.

The host of the challenge URI MUST be the domain of the envelope recipient or a subdomain of it.  A payer MUST verify this against the recipient of the message it sent, and MUST NOT pay a challenge whose URI fails the check.

A receiver SHOULD use the host "pay." followed by the recipient domain, with the path "/t/\<token\>".  A fixed form gives people one rule they can apply without trusting any link: the only payment page is at "pay." and the domain they wrote to, which they can type themselves ({{deployment-stages}}).

Otherwise the structure of the URI is at the discretion of the receiving MTA operator. Because the token can be computed by anyone who knows the sender, recipient and MTA domain ({{token-generation}}), the URI SHOULD also carry a per-challenge secret that appears only in the SMTP reply, and the endpoint SHOULD give the same response for every token it can't accept payment for ({{privacy}}).

## Payment Endpoint {#payment-endpoint}

The challenge URI SHOULD resolve to an HTTP endpoint that:

1. On GET, returns a response with status 402 (Payment Required) ({{Section 15.5.3 of RFC9110}}) carrying x402 {{X402}} payment requirements for the current quote:
    * The amount (the quote's total) and the asset
    * The network and the receiver's pay-to address
    * The token's expiry time
    * Each held message in the quote: when it was received, its price and its expiry, and a key derived from its Message-ID, so that a sending service can match every one to mail it sent ({{payment-by-the-sending-service}})
1. On POST with a valid x402 payment payload for the quote, settles the payment, releases the quoted messages ({{settlement-and-release}}), and returns 200 OK.
{: type="(%c)"}

A quote is a fixed set.  A message held after a payer was quoted belongs to the next quote, and a payment covers exactly the messages it was quoted for.  The endpoint MAY let a payer pay for a subset of the quote.  A receiving MTA MUST NOT hold a message whose quote would then exceed ECONFRI-MAX-PRICE ({{payment-request-fraud}} (e)); it rejects it without a challenge instead.

The endpoint MUST NOT tell a payer that a payment failed, or reopen the quote for another payment, until it has confirmed that the payment was not executed on the settlement network. A settlement service can fail after it has broadcast a transfer; for EIP-3009-style authorizations, the token contract records whether each authorization was used.

A receiver SHOULD publish the address it is paid at in its receiver policy record ({{receiver-policy-record}}), so that wallets and sending services can check that a payment's payee belongs to the domain the message was sent to ({{payment-request-fraud}} (g)).

All ECONFRI payment is an x402 token exchange from a wallet, whether the payer is a person ({{direct-payment}}) or a sending service ({{payment-by-the-sending-service}}).  A payment endpoint MUST NOT accept payment card or bank payments and MUST NOT collect card numbers or account credentials.  There are no exceptions: a genuine ECONFRI payment never involves entering card details, so any request that does is not genuine.  The asset and network are at the receiver's discretion among those x402 supports.

### Payment by the Sending Service {#payment-by-the-sending-service}

A sending service declares that it pays for its own mail by publishing two kinds of DNS TXT record under its MTA domain ({{token-binding}}, the domain the token is bound to):

Policy record, at "\_econfri.\<mta-domain\>":

~~~
v=ECONFRI1
~~~

Key record, at "\<selector\>.\_econfri.\<mta-domain\>":

~~~
v=ECONFRI1; k=ed25519; p=<base64 public key>
~~~

"k" names the key type; "ed25519" {{RFC8032}} is the only type defined here and the default.  "p" is the 32-byte public key. Selectors allow keys to be rotated, as in DKIM {{RFC6376}}.

For a token whose MTA domain publishes a policy record, the endpoint MUST accept payment only in a POST signed with an HTTP Message Signature {{RFC9421}} from one of that domain's keys, and MUST NOT offer a person a way to pay directly.  The signature MUST cover at least "@method", "@target-uri" and the "payment-signature" field (the x402 payment), and MUST carry the parameters "created", "alg" ("ed25519") and "keyid".  The "keyid" is the key record's DNS name; the endpoint MUST refuse a key whose name is not under "\_econfri." followed by the token's MTA domain, so that one service cannot pay for another's mail.  The endpoint SHOULD refuse a "created" more than 300 seconds from its own clock.  A person following the link from a bounce is told that the payment can only be made through the service that sent the message.

A domain that publishes a policy record but no usable key cannot be paid for.  That is the safe failure: messages are held until they expire, and no one else can pay.  A receiving MTA that can tell no one could pay SHOULD reject without a challenge rather than hold the message.

Record rules:

* Any policy record whose first tag is "v=ECONFRI" followed by a version, known or not, means the service pays.  An unknown version MUST NOT reopen direct payment.  Key records of an unknown version are not usable keys.

* A key record with an empty "p=" tag is revoked.  A service rotating keys publishes the new selector before signing with it and keeps the old one until its signatures can no longer be in flight.

* A policy record MAY carry "t=y" (testing): the endpoint then accepts a signed payment from the service but also still offers direct payment.

* A customer that sends under its own domain through a provider MAY delegate by making "\_econfri.\<customer-domain\>" a CNAME to the provider's policy record.  The endpoint then accepts a key under the provider's "\_econfri." name.

* If the policy lookup fails (SERVFAIL, timeout) for a domain for which the endpoint has seen a policy record within the last 30 days, it MUST treat the policy as present.  An attacker must not be able to reopen direct payment by disrupting DNS.

Before it presents a challenge to its user, a sending service that has published a key MUST match the challenge to a message it sent for that user: it recomputes the token from the queued or sent message ({{token-generation}}).  It MUST NOT present a challenge it cannot match, which includes every challenge in backscatter and every forged one.  It presents the challenge in its own interface, next to the message, and pays only after its user confirms ({{payer-requirements}}).

### Direct Payment (Transitional) {#direct-payment}

For a token whose MTA domain does not publish a payment key, the endpoint MAY let a person pay directly from the link in the bounce message.  This lets early deployments work before sending services support the extension.  A direct-payment page:

* MUST be served from the recipient's domain ({{challenge-uri}});
* MUST show the recipient address, the time the message was received, the price and the token's expiry, so that the person can recognize a message they actually sent;
* MUST NOT exceed ECONFRI-MAX-PRICE ({{payment-request-fraud}});
* MUST accept payment only by x402 from the person's own wallet, which shows the payee and the amount and applies its own limits ({{payment-endpoint}});
* MUST ask the wallet for nothing but a single transfer of the quoted amount to the receiver's published payee, and MUST state on the page that this is the only genuine request ({{payment-request-fraud}} (g));
* SHOULD offer a way to contact the receiving operator about the challenge, such as the domain's postmaster address.  This helps a person with a genuine question; it is not evidence that a page is genuine, since a copy of the page can show the same contact.

A receiving operator SHOULD be able to turn direct payment off per domain.

Direct payment ends for each sending service when it publishes a payment key ({{payment-by-the-sending-service}}).  It is part of this Experimental specification only, to let early deployments work; it ends at stage 3 of the deployment stages ({{deployment-stages}}).

Which x402 networks and assets a receiver accepts is its own choice ({{payment-endpoint}}); no other payment rails are permitted.

## Settlement and Release {#settlement-and-release}

In the temporary profile, a paid token is consumed when the sending MTA retries RCPT TO and the receiving MTA finds a paid, unconsumed token for the (MTA domain, sender address, recipient address) tuple.  It is consumable once.

In the hold-and-release profile, a payment releases the held messages of its quote.  Every message a settled payment covers MUST end in exactly one of two outcomes: delivered, or the message's price refunded to the address that paid.  It MUST NOT end both delivered and refunded, or neither.  A receiver that can't deliver a paid message keeps trying for a period it chooses (RECOMMENDED: 24 hours), then refunds it.  It MAY delay a refund, RECOMMENDED by no more than a few days, to allow delivery instead and to protect against abuse of refunds, but it MUST NOT withhold one.  A refund is a transfer to the paying address on the network it paid on; it is never requested by, claimed by or announced to anyone by email ({{payment-request-fraud}} (f)).

A receiver that delivers a released message from its own domain (for example because the original signature can't survive being sent again) MUST keep the receiver's verdict on it visible to the recipient's systems, and MUST attribute recipient feedback on it to the original sender ({{score-computation}} (d) and {{paid-delivery-and-laundering}}).

## Receiver Policy Record {#receiver-policy-record}

A receiving domain publishes its ECONFRI policy in a DNS TXT record under the recipient's domain, next to its MX records:

~~~
_econfri-pay.<recipient-domain>  TXT
   "v=ECONFRI1; pay=<network>:<address>; cur=USD;
    basis=rep; base=0.0001; max=0.05; s=mx1"
~~~

(shown on two lines here).  The record is a tag list as in DKIM {{RFC6376}}.  Tags:

v
: Version, "ECONFRI1".  Required and first.

pay
: The payee: a CAIP-2 {{CAIP2}} network identifier and the address the receiver is paid at on it.  Several may be given, separated by commas, one per network.

cur
: The currency of "base" and "max".  Default "USD".

basis
: How the price is set.  "flat": every challenge costs "base" per held message.  "rep": the price rises from "base" as the sender's reputation falls ({{reputation-model}}, {{cost-function-reference}}), up to "max".  Default "rep".  The receiver does not publish its thresholds or scoring.

base
: The lowest price per message it charges.

max
: The most a single challenge (the total of its quote, {{payment-endpoint}}) can cost.  It MUST NOT exceed ECONFRI-MAX-PRICE ({{payment-request-fraud}} (e)).  Default and upper bound: ECONFRI-MAX-PRICE.

fc
: The guaranteed floor of the first-contact allowance ({{first-contact-allowance}}), as "\<recipients\>/\<hours\>", e.g. "fc=2/24".  The receiver's actual allowance may be higher.

s
: Selectors of the keys it signs payment requests with, separated by commas.  When present, every challenge from this domain carries a code challenge ({{challenge-text}}) and every payment request is signed ({{signed-payment-request}}).

t
: "y" when the receiver is testing: it takes payment on test networks only, whose coins have no value.  Every network in "pay" MUST then be a test network.  A payer MUST refuse to pay on any other network, even one the record names, and MUST treat a network it does not know to be a test network as a main network.  Because nothing of value moves, a payer MAY report a failed check of {{signed-payment-request}} rather than act on it.  "n", or no "t" tag, allows main networks, and a receiver MAY still name test networks alongside them.  A receiver MUST remove "t=y" before it names a main network in "pay", and MUST NOT offer payment on a main network while its record carries "t=y".

Key records use the format of {{payment-by-the-sending-service}}, at "\<selector\>.\_econfri-pay.\<recipient-domain\>".  They are in their own name space, not under "\_econfri.", so a receiving MTA's key can never sign a payment as a sending service, and the reverse. A key record for a receiver MAY instead be published as a JSON Web Key Set at "https://pay.\<recipient-domain\>/.well-known/ econfri/jwks.json"; a payer that finds both uses the DNS record.

The published "max" is a commitment.  A receiving MTA MUST NOT issue a challenge above it and MUST reject a message without a challenge rather than hold one whose quote would exceed it.  A payer MUST refuse a challenge priced above it.  A sender can read the record before it sends, to learn that a domain may challenge and what that can cost at most, and a sending service can set its users' payment limits from it.  "basis" and "base" are informative: they let a sender anticipate a price, not dispute one, except that a "flat" domain MUST NOT charge more than "base" per message.

A payer that finds an "s" tag MUST make the checks of {{signed-payment-request}} for every payment request from that domain and MUST refuse one that is unsigned or fails them, except as "t=y" allows.  If the record lookup fails (SERVFAIL, timeout) for a domain whose record it has seen with an "s" tag within the last 30 days, it MUST treat the tag as present, so that disrupting DNS cannot remove the requirement. A domain that stops signing removes the tag and keeps its keys published until requests signed with them have expired.

A receiver that changes "max" or "pay" applies the change to new challenges only.  Payers use the record as it is when they verify, so a receiver SHOULD lower "max" or change "pay" only after the record's TTL has passed since its last challenge under the old values, or keep both payees valid meanwhile.

## Signed Payment Request {#signed-payment-request}

A receiver that publishes signing keys includes a signed payment request in every 402 response ({{payment-endpoint}} (a)): in the x402 payment requirements' "extra" object as the member "econfriRequest", and on a direct-payment page in a form the payer's wallet can read.  It is a JSON Web Signature {{RFC7515}} in compact serialization, with "alg" "EdDSA" {{RFC8037}} and "kid" the key's selector, over these claims:

iss
: The recipient domain.

rcpt
: The envelope recipient.

from
: The envelope sender.

tok
: The token ({{token-generation}}).

cv
: The code verifier ({{challenge-text}}), base64url.

items
: For each message in the quote: "mid", the lowercase hexadecimal SHA-256 of its Message-ID field value with surrounding whitespace removed (empty for the temporary profile), and "price".

amt, cur
: The quote's total, as in the challenge text.

net, payTo
: The network (CAIP-2) and the payee address.

iat, exp
: Issue time and the token's expiry, in seconds since 1970-01-01T00:00:00Z.

The subject of a message is never included.

Before it pays, or asks its user to, a payer that can make these checks MUST make all of them and MUST refuse the request if any fails:

1. The signature verifies with the key "\<kid\>.\_econfri-pay." under the domain in "iss", and "iss" is the domain of "rcpt".
1. The SHA-256 of "cv" equals the code challenge in the SMTP reply it received, or in the delivery status notification its own system generated ({{payer-requirements}}).
1. "tok" and every "mid" it pays for match mail it sent ({{token-generation}}).
1. The transfer it is asked to authorize has exactly the payee "payTo" on network "net", which is also a "pay" value in the receiver policy record, and an amount no greater than "amt", which is no greater than the record's "max".
1. "exp" has not passed.
{: type="(%d)"}

Check (4) defeats a page that proxies a genuine request but asks the wallet to pay someone else.  Check (2) ties the request to the SMTP transaction, so a request cannot be reused for another challenge.  The payer also holds a quote signed by the receiver, evidence in a refund or pricing dispute ({{toll-receivers-and-bounce-amplification}}).

# Token Lifecycle {#token-lifecycle}

## States {#states}

In the temporary profile, a payment token proceeds through:

~~~
pending -> paid -> consumed
   \-> expired
~~~

pending
: Created when the challenge is issued.  Awaiting payment.

paid
: Payment has been settled.  The token may be consumed by a subsequent RCPT TO attempt.

consumed
: The token has authorized one RCPT TO.  Terminal.

expired
: The token's expiry time passed without payment. Terminal.

In the hold-and-release profile, the token stays open while any message is held under it, and each held message proceeds through:

~~~
held -> paid -> delivered
  |        \-> refunded
  \-> expired
~~~

held
: The message is held and appears in the token's quote.

paid
: A settled payment covered the message; it is being released.

delivered
: The message was delivered.  Terminal.

refunded
: The message could not be delivered and its price was refunded to the payer ({{settlement-and-release}}).  Terminal.

expired
: The message's expiry passed without payment; the copy is deleted.  Terminal.

A resend of a delivered message is accepted and discarded ({{hold-and-release-profile}}).  A resend of a refunded or expired message is a new message and may be challenged again.

## Expiry {#expiry}

Tokens and held messages MUST have an expiry time.  The default SHOULD be 72 hours from the challenge, and it MUST NOT exceed 7 days.  Receiving MTAs MAY configure shorter periods.  A message within a short margin of its expiry SHOULD no longer be offered for payment, so that a payment never races the deletion of the copy it pays for.

Expired tokens and held messages SHOULD be cleaned up periodically by the receiving MTA.

## Token Binding {#token-binding}

Each token MUST be bound to a specific tuple of:

* MTA domain: the organizational domain of the passing DKIM signature that is aligned with the envelope sender's organization.  Where a message carries several signatures, that one is used, not the first listed.  (A challenge can only be issued when such a signature exists, {{payment-request-fraud}} (c).)
* Envelope sender (MAIL FROM)
* Envelope recipient (RCPT TO)

The MTA domain is not taken from EHLO/HELO, which proves nothing and is not available to every receiver.  A token bound to one tuple MUST NOT be accepted for a different tuple.  This prevents token replay attacks.

## Token Generation {#token-generation}

The token SHOULD be generated as a cryptographic hash of the binding tuple:

~~~
token = SHA-256(mta_domain || "|" || mail_from || "|"
        || rcpt_to)
~~~

where "\|\|" denotes concatenation, and each field is converted to ASCII lowercase first.  "\|" cannot occur in the MTA domain (it is not valid in a domain name), and a receiving MTA MUST NOT issue a challenge for a recipient address containing it.  It may occur in the local part of mail\_from, but because the first and last "\|" are then always the field separators, distinct tuples never share an input, and the encoding is unambiguous.

This makes the token deterministic for a given tuple, allowing the receiving MTA to regenerate it for verification without storing the token value itself (only the hash need be stored in the database).  It also lets the sending MTA recompute the token from a message in its own queue, and so confirm that a challenge is for mail it actually sent ({{payer-requirements}}).

# Enhanced Status Codes {#enhanced-status-codes}

This document requests registration of the following enhanced status codes in the IANA "SMTP Enhanced Status Codes" registry {{RFC5248}}, using the enhanced status code syntax of {{RFC3463}}:

## X.7.30 - Economic Challenge Issued {#x-7-30-economic-challenge-issued}

Code
: X.7.30

Sample Text
: Sender verification required Associated basic

status code
: 450 (temporary profile) or 554 (hold-and-release profile)

Description
: The receiving MTA has determined that the sender's reputation is below the economic challenge threshold.  The reply carries the ECONFRI challenge text: price, token and a URI where payment may be submitted.  Payment does not raise the sender's reputation.

Reference
: \[this document\]

Submitter
: D. Bryar

Change controller
: IESG

## X.7.31 - Economic Challenge Denied {#x-7-31-economic-challenge-denied}

Code
: X.7.31

Sample Text
: Sender reputation too low Associated basic

status code
: 450

Description
: The receiving MTA has determined that the sender's reputation is below the reject floor, or that a challenge may not be issued to this sender.  No challenge is offered.  The sender must improve its reputation through other channels before attempting delivery to this recipient.

Reference
: \[this document\]

Submitter
: D. Bryar

Change controller
: IESG

## X.7.30 (Success) - Economic Challenge Satisfied {#x-7-30-economic-challenge-satisfied}

Code
: X.7.30

Sample Text
: Challenge satisfied Associated basic

status code
: 250

Description
: A previously issued economic challenge has been satisfied.  The recipient address is accepted for this transaction.

Reference
: \[this document\]

Submitter
: D. Bryar

Change controller
: IESG

# Interaction with Existing Extensions {#interaction-with-existing-extensions}

## STARTTLS (RFC 3207) {#starttls}

Challenge URIs MUST use the HTTPS scheme.  The SMTP connection itself SHOULD be protected by STARTTLS, but the challenge mechanism does not depend on the transport encryption state of the SMTP session. See {{RFC3207}}.

## SPF (RFC 7208), DKIM (RFC 6376), DMARC (RFC 7489) {#spf-dkim-dmarc}

ECONFRI is complementary to authentication extensions. Reputation scoring SHOULD incorporate SPF, DKIM, and DMARC results as input signals.  A sender with valid authentication that nonetheless generates spam complaints will still be subject to economic challenges. See {{RFC7208}}, {{RFC6376}} and {{RFC7489}}.

## ARC (RFC 8617) {#arc}

Authenticated Received Chain (ARC) results SHOULD be considered when computing reputation for forwarded messages to avoid penalizing legitimate mail forwarders. See {{RFC8617}}.

## SIZE (RFC 1870) and 8BITMIME (RFC 6152) {#size-and-8bitmime}

ECONFRI does not change message size or encoding.  In the hold-and-release profile the receiver stores the message as received, and a receiver that delivers a released copy MUST preserve its body exactly. See {{RFC1870}} and {{RFC6152}}.

## PIPELINING (RFC 2920) {#pipelining}

When PIPELINING is in use, a 450 response to RCPT TO in the temporary profile is processed as part of the pipelined response stream, per standard PIPELINING semantics. See {{RFC2920}}.

# Implementation Considerations {#implementation-considerations}

## Backward Compatibility {#backward-compatibility}

An MTA that does not implement ECONFRI treats a challenge as an ordinary rejection, and the challenge text reaches the sender in a delivery status notification:

* Temporary profile: the message is queued for retry, and a bounce is generated when the retry limit is reached.
* Hold-and-release profile: a bounce is generated at once, while the receiver holds the message.
* A person reading the bounce can follow the challenge URI and, while their sending service does not support this extension, pay directly ({{direct-payment}}).  In the hold-and- release profile the message is then delivered without a resend.

This degraded mode is intentional.  The system is designed to work without universal adoption.

## Mailbox Existence Oracles {#mailbox-existence-oracles}

Receiving MTAs MUST NOT use different responses for valid and invalid recipients when reputation-based challenges are active: an invalid recipient receives the same response as a sender refused without a challenge ({{rejection-without-challenge}}), never a challenge. This prevents the economic challenge mechanism from being used as a mailbox-existence oracle.  The same applies to temporary failures: rate limiting and greylisting MUST be applied to an invalid recipient exactly as to a valid one, so that a sender cannot tell the two apart by which of them it is asked to retry.

## Resource Exhaustion {#resource-exhaustion}

The payment endpoint SHOULD implement rate limiting to prevent denial-of-service attacks against the challenge verification infrastructure.

## Database Requirements {#database-requirements}

The receiving MTA MUST maintain persistent state for:

* Reputation scores (per sender, domain, IP, and composite)
* Payment tokens, and in the hold-and-release profile the held messages, their quotes and their states ({{states}})
* Settlements, recorded before a payment is submitted for settlement, so that an interrupted settlement can be resolved against the settlement network ({{payment-endpoint}})
* Refunds, keyed so that each can happen only once
* Feedback events (post-delivery outcome tracking), with a retention limit

Payment records SHOULD NOT share a store whose exhaustion by reputation data could stop payments or releases.  The specific storage mechanism is not specified by this document.

## Implementation Status {#implementation-status}
{: removeInRFC="true"}

This section records the status of known implementations, as described in {{RFC7942}}.

A reference implementation, cloud-smtp, is available at https://github.com/nexustech-au/cloud-smtp under the Apache 2.0 license.  It runs on Cloudflare Workers behind Cloudflare Email Routing, a hosted MX that decides after DATA, so it implements the hold-and-release profile without the EHLO keyword ({{extension-behavior}}).  The platform prefixes its own reply code, so challenges are sent as "555 5.7.1 ECONFRI 402 ...".  Payment is x402 version 2 ("exact" scheme, EIP-3009 authorizations {{EIP3009}}), USDC on the Base Sepolia test network, settled through public facilitators with failover.  A reference sending agent implements {{payment-by-the-sending-service}}.

Results to December 2026:

* The challenge reached senders through Gmail, Postfix and a Microsoft 365 tenant behind a filtering gateway.  The gateway kept the full reply in the SMTP transcript but shortened the summary line and rewrote the URI through its link scanner ({{challenge-text}}).

* A person paid from a bounce with a browser wallet.  The held message was released 5.5 seconds after payment and delivered once.

* A sending service paid in a signed request ({{payment-by-the-sending-service}}), refused forged challenges, backscatter and URIs on look-alike hosts, and the endpoint refused unsigned payment for its domain.  A resend after payment was discarded without affecting the release.

* A domain spoofed through its own SPF record received no challenge and no change to its reputation ({{reputation-binding}}).

* Payments of 0.0003 to 0.014 USD settled, with the facilitator paying the network fee.  One public facilitator ran out of funds for fees during the tests: a receiver should not depend on a single settlement service.

* A two-week shadow period on a production domain, measuring whether legitimate mail stays free, was under way.

# Security Considerations {#security-considerations}

## Payment Token Theft {#payment-token-theft}

If a payment token is intercepted, an attacker could consume it before the legitimate payer.  Tokens SHOULD be transmitted only over HTTPS.  The challenge URI MUST use the HTTPS scheme.

## Reputation Manipulation {#reputation-manipulation}

An attacker could attempt to lower a legitimate sender's reputation by forging negative feedback.  Receiving MTAs SHOULD validate that feedback events correspond to actually delivered messages and are generated by authenticated recipients.

## Challenge Flooding {#challenge-flooding}

An attacker could trigger large numbers of challenge responses to overwhelm the payment endpoint.  The receiving MTA SHOULD rate-limit challenge generation per source IP.

## Economic Denial of Service {#economic-denial-of-service}

An attacker could pay to deliver messages solely to generate spam complaints and lower a target sender's reputation, or complain about a large sender's mail from a few mailboxes. Complaints SHOULD count as a rate over the sender's volume to the complaining recipient's domain, deduplicated per recipient, so that one recipient domain can move a sender's reputation by only a bounded amount.

## Privacy {#privacy}

Reputation scores are maintained per-sender and per-domain. Receiving MTAs SHOULD NOT share reputation scores with third parties without explicit consent.  The challenge URI SHOULD NOT embed the recipient address in plaintext.

The token is a hash of values that are often guessable ({{token-generation}}), so anyone who guesses them can compute it.  A payment endpoint that answers differently for held, paid and unknown tokens, or that shows held messages to anyone with the token, reveals who is writing to whom and how the sender scores.  The per-challenge secret and uniform responses of {{challenge-uri}} prevent this, and the endpoint SHOULD rate-limit requests.

## Payment-Request Fraud {#payment-request-fraud}

Requests for small payments are an established fraud lure (for example, text messages claiming unpaid road tolls), and forged delivery-failure notices are a common phishing pretext. An attacker does not need ECONFRI to send "your message was rejected; pay to deliver it".  The risk is that ECONFRI makes such a request look normal.  The following rules make every genuine challenge distinguishable from a forged one:

1. A receiving MTA MUST NOT send a payment request as an email message: no auto-reply, no notification, and no delivery status notification of its own.  A challenge exists only in the SMTP reply to a transaction the sending MTA initiated.  Any email message presenting itself as an ECONFRI payment request from a receiving domain is therefore not genuine.
1. A receiving MTA MUST NOT ask a recipient to pay for mail addressed to them.  Payment is only ever requested of the sender.
1. A receiving MTA MUST NOT issue a challenge unless the envelope sender is authenticated: SPF {{RFC7208}} passes for the MAIL FROM domain, and the message carries a valid DKIM signature from a domain in the MAIL FROM domain's organization.  SPF alone is not enough, because it can pass for anyone on shared infrastructure the domain's SPF record authorizes.  Otherwise the challenge would be carried in a bounce to whatever return path the client supplied, turning the receiver into a source of genuine payment requests sent to bystanders.  Such messages receive the 4.7.31 response instead.
1. The challenge URI host MUST be within the recipient's domain ({{challenge-uri}}), so a request pointing anywhere else is not genuine.  Software MUST check this against the token's recipient.  A person may not be able to: a sending system can rewrite the URI in a bounce ({{challenge-text}}), so the page itself, served from the recipient's domain and asking only for the request in (g), is what a person can check.
1. A challenge MUST NOT exceed ECONFRI-MAX-PRICE, defined as 1 USD or its equivalent at the time of the challenge, nor the "max" in the receiver policy record ({{receiver-policy-record}}).  A payer MUST refuse a larger challenge.  A request for more than this is not genuine.
1. A refund ({{settlement-and-release}}) is never requested, claimed or announced by email; it arrives at the paying address unprompted.  Any message inviting someone to claim an ECONFRI refund is not genuine.
1. The only genuine payment request is a single transfer of the quoted amount to the receiver's published payee ({{payment-endpoint}}).  A request to approve a token allowance, or to sign anything else, is not genuine.  Moving payment from cards to wallets removes card capture, but it changes the target of phishing rather than removing it: a look-alike page can ask a wallet to sign.  Direct payment ({{direct-payment}}) therefore remains transitional.
1. A receiver SHOULD sign its payment requests ({{signed-payment-request}}). A forged page can copy or proxy a genuine request, but it cannot change the payee or amount without breaking the signature, and it cannot produce a request for a challenge the receiver did not issue.  A page cannot vouch for itself: an indication on a page that it is verified is not evidence, because a forged page can show the same.  The checks of {{signed-payment-request}} are made by the payer's wallet or sending service.  A person whose wallet does not make them cannot verify a request; for them, (a), (d) and (g) remain the protection.
{: type="(%c)"}

## Payer Requirements {#payer-requirements}

An agent that pays challenges automatically (an MTA, a mail provider, or a wallet) MUST:

* pay only challenges it received in an SMTP reply to its own transaction, or found in a delivery status notification it generated itself, and never a challenge found in the content of an inbound message;

* recompute the token from the queued message ({{token-generation}}) and refuse a challenge whose token does not match;

* match every message in the quote it pays ({{payment-endpoint}}) to mail it sent, and pay only for those, or for a subset;

* apply the checks in {{payment-request-fraud}} (d) and (e), and the checks of {{signed-payment-request}} where the recipient's domain publishes signing keys ({{receiver-policy-record}}).

It MUST NOT pay a challenge on a reply to mail it received from the challenged recipient, or on mail to a recipient that has written to the sender: both are established correspondence ({{established-correspondence}}), which an honest receiver never challenges.  It SHOULD treat such a challenge as evidence of a toll receiver ({{toll-receivers-and-bounce-amplification}}) and report it to the person rather than offer it for payment.

It SHOULD enforce per-recipient-domain and per-period spending limits, and SHOULD ask a person before paying a recipient domain for the first time.  It MUST NOT pay automatically for mail sent in response to a message or to the action of someone other than the sender's owner: automatic replies (Auto-Submitted "auto-replied" {{RFC3834}}), confirmations and notifications that a third party can cause to be sent (such as a sign-up confirmation), delivery status notifications, and list traffic.

Other auto-generated mail (Auto-Submitted "auto-generated"), such as a message an automated agent composes on its owner's behalf, MAY be paid automatically only within a spending mandate that the sender's owner has set for that sender.  The mandate MUST limit the price paid per message and the total per period, and the payer MUST ask a person before paying a recipient domain for the first time under it.  These rules keep a payer out of mail loops, bounce amplification and toll domains ({{toll-receivers-and-bounce-amplification}}): a third party can cause the first kind of mail to be sent to a toll domain, but not mail an owner's agent chooses to send, and a toll domain first reached by an agent still needs a person's approval.

Providers SHOULD present a challenge to their user in their own interface rather than as a bare link in a bounce, and a provider that does so MUST NOT also show the bare link.

A sending service that has published a payment key ({{payment-by-the-sending-service}}) MUST obtain its user's confirmation in its own interface before paying a challenge for that user's message, except where the user has configured automatic payment within limits.  For that service's users, the service's interface, not a link in a message, is the only place to pay.

## Toll Receivers and Bounce Amplification {#toll-receivers-and-bounce-amplification}

A receiving domain sets its own prices.  A malicious operator, or an attacker who has taken over a legitimate domain's configuration, can place every sender in the challenge band. Every message sent to that domain then produces a genuine, authenticated bounce from the sender's own provider, carrying a payment request whose URI passes the check in {{challenge-uri}}. If the domain is widely written to (a published support address, a sign-up flow, a compromised popular domain), this becomes large-scale payment solicitation delivered through legitimate mail systems.

The price ceiling bounds the loss per message, and the payer requirements in {{payer-requirements}} bound it per user.  In addition:

* A receiving MTA SHOULD NOT challenge a sender that passes DMARC {{RFC7489}} and of which it holds no negative history, while the sender is within the floor of its first-contact allowance published in the receiver policy record ({{first-contact-allowance}}).  An honest receiver can always meet this, and a sending provider knows how many distinct recipients at the domain it has written to, so a provider that sees authenticated first contacts challenged within the published floor, or a receiver that publishes no floor or a floor of zero, has evidence of a toll receiver.

* A challenge on a reply, or on mail to an established correspondent ({{established-correspondence}}), is evidence of a toll receiver in itself.  It is never paid, and a sending provider SHOULD count it against the challenging domain.

* Sending providers SHOULD track the share of their users' authenticated mail that each receiving domain challenges, and SHOULD stop presenting, or warn about, challenges from domains whose rate is anomalous.

* Receiving operators SHOULD monitor their own challenge rate and alert on sudden changes, which may indicate a compromised configuration.

A modelling study of these attacks (forged notices, toll receivers with organic and spoofed traffic, honest receivers abused for backscatter, and reputation poisoning) found that receiver-side rules ({{reputation-binding}} and {{payment-request-fraud}}) remove the attacks that use honest receivers, but only payment through the sending service's own interface ({{payment-by-the-sending-service}} and {{payer-requirements}}) removes the advantage a toll receiver gains from genuine bounces.

The study cannot predict adoption, so the deployment guidance does not depend on it.  The added risk comes from a genuine flow that teaches people to enter payment details on a page reached from a bounce, and from bounces that no one checks against sent mail.  Accordingly:

* No ECONFRI payment, direct or by a sending service, uses card or bank rails or collects card details ({{payment-endpoint}}). All payment is an x402 token exchange from a wallet, at every stage.

* The sending-service side ({{payment-by-the-sending-service}}) SHOULD be implemented and available before this extension is promoted for wide receiver deployment.

* Sending services SHOULD publish a payment key and match challenges to sent mail as soon as challenges appear in their users' bounces.

* Implementations SHOULD stop offering direct payment if forged ECONFRI payment requests, or captured payment signatures, are observed in use.

Measured validation of these risks at scale is future work; functional results are in {{implementation-status}}.

## Paid Delivery and Laundering {#paid-delivery-and-laundering}

Payment must not turn mail the receiver would otherwise refuse into trusted mail.  A receiving MTA MUST NOT challenge a message that its content checks (phishing findings, quarantine or block rules) would reject or quarantine; it applies those outcomes instead.  A receiver that delivers a released message from its own domain ({{settlement-and-release}}) gives it that domain's authentication, so it MUST keep the original sender identifiable to the recipient (for example in Reply-To and an original-sender field), MUST carry its verdict on the message, and MUST NOT let the original sender's display name imitate an address.

## Deployment Stages {#deployment-stages}

ECONFRI is fully protected only when both sides support it: the receiver signs its payment requests ({{signed-payment-request}}), and the sending service matches each challenge to mail it sent and presents it in its own interface ({{payment-by-the-sending-service}} and {{payer-requirements}}). Until then a person may meet a payment request in a bounce, which is the pattern that payment fraud imitates.  Deployment therefore proceeds in stages.  Each stage keeps the measures of the stages before it, and the condition for moving on is measured, not dated.  The goal of the last stage is that no person is ever asked to pay from an email message, so that any such request is fraudulent by definition.

Stage 0, pilot.  The receiver computes and records challenges but delivers all mail, and any payment uses a test network. Move on when the receiver's measurements show that legitimate mail is rarely challenged and that challenges reach senders intact.

Stage 1, receiver only.  The receiver challenges and people may pay directly ({{direct-payment}}).  This stage creates the risk, so a receiver in it:

* MUST publish a receiver policy record with signing keys and sign every payment request ({{receiver-policy-record}} and {{signed-payment-request}}), so that each wallet or sending service that adopts the checks is protected from then on;
* SHOULD use the fixed payment host of {{challenge-uri}} and say in the challenge text that it is the only payment page;
* SHOULD keep "max" low and challenges rare, and MUST NOT challenge authenticated first contact within its published first-contact allowance ({{first-contact-allowance}} and {{toll-receivers-and-bounce-amplification}});
* MUST be able to turn direct payment off per domain, and MUST turn it off on evidence of forged ECONFRI requests or captured payment signatures;
* SHOULD monitor its challenge rate and report forged ECONFRI requests to the anti-phishing reporting channels it uses.

Stage 1 is for a limited number of receivers.  The extension SHOULD NOT be deployed widely, or promoted to end users, in this stage.  Move on when at least one sending service implements {{payment-by-the-sending-service}} and at least one wallet makes the checks of {{signed-payment-request}}.

Stage 2, sender support.  Sending services publish payment keys and present challenges in their own interface, and wallets make the checks of {{signed-payment-request}}.  Direct payment remains only for senders whose service has not published a policy ({{payment-by-the-sending-service}}).  A receiver measures the share of its challenges that go to senders with a payment policy.  Move on when most of them do.

Stage 3, at scale.  Direct payment ends.  A receiver answers a sender that has no payment policy with a temporary failure or a rejection without challenge, never with a payment link that a person would see.  Every payment is made in the interface of a service the person already uses.  The rule that anti-phishing education can then teach is absolute: a payment request in an email, a bounce or a web page reached from one is never genuine.

A receiver that cannot meet a stage's measures stays in the earlier stage.  Evidence of forged requests or captured signatures in use returns direct payment to stage 0 for every receiver that observes it.

# IANA Considerations {#iana-considerations}

## SMTP Service Extension Registration {#smtp-service-extension-registration}

This document requests registration of the following SMTP service extension:

Keyword
: ECONFRI

Description
: Economic Friction

Reference
: \[this document\]

Parameters
: threshold, floor (both optional)

Additional verbs
: none

Added behavior
: Rejection replies carrying the ECONFRI challenge text ({{challenge-text}}) for senders below the reputation threshold, at RCPT TO or after DATA

## SMTP Enhanced Status Code Registration {#smtp-enhanced-status-code-registration}

This document requests registration of three enhanced status codes as specified in {{enhanced-status-codes}}.

## Well-Known URI Registration {#well-known-uri-registration}

This document requests registration of the following well-known URI:

URI suffix
: econfri

Change controller
: IETF

Reference
: \[this document\] Related information: The /.well-known/econfri endpoint MAY be used for ECONFRI capability discovery and metadata publication.

## Underscored DNS Node Names {#underscored-dns-node-names}

This document requests the following entries in the "Underscored and Globally Scoped DNS Node Names" registry {{RFC8552}}:

RR Type   \_NODE NAME     Reference TXT       \_econfri       \[this document\], {{payment-by-the-sending-service}} TXT       \_econfri-pay   \[this document\], {{receiver-policy-record}}

--- back

# Example Sessions {#example-sessions}

## Unknown Sender (Accepted) {#unknown-sender}

~~~
S: 220 mx.example.com ESMTP cloud-smtp
C: EHLO mail.sender.example
S: 250-mx.example.com
S: 250-ECONFRI threshold=50 floor=5
S: 250-SIZE 52428800
S: 250-8BITMIME
S: 250-ENHANCEDSTATUSCODES
S: 250 STARTTLS
C: MAIL FROM:<user@sender.example>
S: 250 2.1.0 OK
C: RCPT TO:<alice@example.com>
S: 250 2.1.5 OK
C: DATA
S: 354 Start mail input
C: Subject: Meeting tomorrow
C: ...
C: .
S: 250 2.0.0 OK
C: QUIT
S: 221 2.0.0 Bye
~~~

## Low-Reputation Sender (Challenged, Temporary Profile) {#low-reputation-sender}

~~~
S: 220 mx.example.com ESMTP cloud-smtp
C: EHLO mail.spammer.net
S: 250-mx.example.com
S: 250-ECONFRI threshold=50 floor=5
S: 250 ENHANCEDSTATUSCODES
C: MAIL FROM:<offers@spammer.net>
S: 250 2.1.0 OK
C: RCPT TO:<alice@example.com>
S: 450 4.7.30 ECONFRI 402 price=0.000631 USD
   token=a229c8...d2303
   pay=https://pay.example.com/t/a229c8...d2303
C: QUIT
S: 221 2.0.0 Bye
~~~

~~~
[The sending service, or a person from the bounce, pays
 $0.000631 (score 40); the token is marked as paid]
~~~

~~~
S: 220 mx.example.com ESMTP cloud-smtp
C: EHLO mail.spammer.net
S: 250-mx.example.com
S: 250-ECONFRI threshold=50 floor=5
S: 250 ENHANCEDSTATUSCODES
C: MAIL FROM:<offers@spammer.net>
S: 250 2.1.0 OK
C: RCPT TO:<alice@example.com>
S: 250 2.7.30 OK
C: DATA
S: 354 Start mail input
C: Subject: Special offer
C: ...
C: .
S: 250 2.0.0 OK
C: QUIT
S: 221 2.0.0 Bye
~~~

## Very Low Reputation (Rejected Without Challenge) {#very-low-reputation}

~~~
S: 220 mx.example.com ESMTP cloud-smtp
C: EHLO botnet-node.example
S: 250-mx.example.com
S: 250-ECONFRI threshold=50 floor=5
S: 250 ENHANCEDSTATUSCODES
C: MAIL FROM:<spam@botnet.example>
S: 250 2.1.0 OK
C: RCPT TO:<alice@example.com>
S: 450 4.7.31
C: QUIT
S: 221 2.0.0 Bye
~~~

## Hold-and-Release Profile (Challenged, Then Paid) {#hold-and-release-profile-2}

The receiver decides after DATA, holds the message and rejects it with the challenge text (long lines are wrapped here):

~~~
C: MAIL FROM:<sales@sender.example>
S: 250 2.1.0 OK
C: RCPT TO:<alice@example.com>
S: 250 2.1.5 OK
C: DATA
S: 354 Start mail input
C: Subject: Quote for your project
C: ...
C: .
S: 554 5.7.30 ECONFRI 402 price=0.000631 USD
   token=8ea8484fdbaaead1e909eadac69c6dc984dad276c3f543c826a2
   00782292106b pay=https://pay.example.com/t/8ea8484f...106b
   c=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM
~~~

with, in the recipient's DNS:

~~~
_econfri-pay.example.com      TXT  "v=ECONFRI1;
   pay=eip155:8453:0x...; basis=rep; base=0.0001; max=0.05;
   s=mx1"
mx1._econfri-pay.example.com  TXT  "v=ECONFRI1; k=ed25519;
   p=<base64 public key>"
~~~

The 402 response carries the signed payment request ({{signed-payment-request}}).  The sending service verifies it against the code challenge in the reply and its queued message, and checks the payee and the price against the record, before it shows the challenge to anyone.

The sending service recomputes the token from its queued message, matches it, asks its user, then fetches the quote:

~~~
GET /t/8ea8484f...106b HTTP/1.1
Host: pay.example.com
Accept: application/json
~~~

~~~
HTTP/1.1 402 Payment Required
PAYMENT-REQUIRED: <base64 x402 payment requirements>
~~~

and pays it in a request signed with its published key:

~~~
POST /t/8ea8484f...106b/pay HTTP/1.1
Host: pay.example.com
PAYMENT-SIGNATURE: <base64 x402 payment>
Signature-Input: sig1=("@method" "@target-uri"
   "payment-signature");created=1796564014;
   keyid="s1._econfri.sender.example";alg="ed25519"
Signature: sig1=:<base64 Ed25519 signature>:
~~~

~~~
HTTP/1.1 200 OK
~~~

The receiver delivers the held message.  If the sending MTA later resends it, the resend is accepted and discarded:

~~~
C: DATA
...
S: 250 2.0.0 OK
~~~

# Cost Function Reference {#cost-function-reference}

This appendix provides a RECOMMENDED cost function for computing payment amounts.  Implementations MAY use any cost function that satisfies the constraints in {{reputation-model}}.

The recommended function is:

~~~
cost = max(minUnit,
           baseCost * exp(exponent * (1 - score / threshold)))
~~~

Where: baseCost  = 0.0001  (USD) exponent  = 9.21    (ln 10000; cost at score 0 = 10000 \* baseCost) threshold = 50 minUnit   = 0.000001  (USD; amounts are rounded up to this unit) score     = sender's current reputation score

This produces:

~~~
Score 49:  $0.000121
Score 45:  $0.000252
Score 40:  $0.000631
Score 30:  $0.003981
Score 20:  $0.025114
Score 10:  $0.158447
Score  5:  $0.397986
Score  0:  $0.999660
~~~

Amounts MUST NOT be rounded down to a currency unit larger than the minimum unit; rounding to whole cents, for example, would make the gate free for scores near the threshold.

The convex shape ensures that minor reputation infractions incur nominal cost while persistent abuse becomes rapidly prohibitive.

