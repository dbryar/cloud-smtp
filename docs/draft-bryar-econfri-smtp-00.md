```
Internet-Draft                                                D. Bryar
Intended status: Experimental                              Independent
Expires: June 9, 2027                               December 6, 2026


        Economic Friction Extension for SMTP (ECONFRI)
                   draft-bryar-econfri-smtp-00

Abstract

   This document defines an extension to the Simple Mail Transfer
   Protocol (SMTP) that enables a receiving Mail Transfer Agent (MTA)
   to advertise support for reputation-gated economic challenges.
   When a sender's computed reputation falls below a domain-configured
   threshold, the receiving MTA MAY issue a temporary rejection at
   RCPT TO containing a machine-readable payment challenge URI.  The
   sending MTA or a human operator MAY satisfy the challenge to obtain
   a single delivery attempt.

   The extension introduces the ESMTP service keyword "ECONFRI"
   (Economic Friction), a structured format for challenge metadata in
   temporary rejection responses, and a token-based payment
   verification mechanism.

Status of This Memo

   This Internet-Draft is submitted in full conformance with the
   provisions of BCP 78 and BCP 79.

   Internet-Drafts are working documents of the Internet Engineering
   Task Force (IETF).  Note that other groups may also distribute
   working documents as Internet-Drafts.  The list of current
   Internet-Drafts is at https://datatracker.ietf.org/drafts/current/.

   Internet-Drafts are draft documents valid for a maximum of six
   months and may be updated, replaced, or obsoleted by other documents
   at any time.  It is inappropriate to use Internet-Drafts as
   reference material or to cite them other than as "work in progress."

   This Internet-Draft will expire on June 9, 2027.

Copyright Notice

   Copyright (c) 2026 IETF Trust and the persons identified as the
   document authors.  All rights reserved.

   This document is subject to BCP 78 and the IETF Trust's Legal
   Provisions Relating to IETF Documents
   (https://trustee.ietf.org/license-info) in effect on the date of
   publication of this document.  Please review these documents
   carefully, as they describe your rights and restrictions with
   respect to this document.


Table of Contents

   1.  Introduction
   2.  Conventions and Definitions
   3.  ESMTP Extension
   4.  Reputation Model
   5.  Challenge Response Format
   6.  Payment Verification Flow
   7.  Token Lifecycle
   8.  Enhanced Status Codes
   9.  Interaction with Existing Extensions
   10. Implementation Considerations
   11. Security Considerations
   12. IANA Considerations
   13. References
   Appendix A.  Example Sessions
   Appendix B.  Cost Function Reference
   Author's Address


1.  Introduction

   The Simple Mail Transfer Protocol [RFC5321] provides no mechanism
   for a receiving MTA to impose economic cost on message submission.
   The cost of sending email is borne almost entirely by the receiver
   in the form of filtering infrastructure, storage, and human
   attention.  Rao and Reiley [RAO2012] measured this externality at
   a ratio of approximately 100:1 (social cost to spammer revenue).

   Prior attempts to address this asymmetry through computational
   proof-of-work [HASHCASH] failed because the cost could be
   amortized by specialized hardware and botnets.  Sender
   certification services [GOODMAIL] failed because they required a
   centralized intermediary.  Flat per-message postage proposals
   failed because they imposed symmetric cost on legitimate and
   abusive senders alike.

   This document specifies an SMTP extension that enables receiving
   MTAs to issue economic challenges to senders whose computed
   reputation falls below a locally configured threshold.  The
   extension is designed so that:

   (a)  Unknown senders are never challenged (neutral reputation
        is above the threshold);

   (b)  The cost of a challenge is determined by the receiving
        domain's local policy and the sender's reputation;

   (c)  Payment grants exactly one delivery attempt and does not
        modify the sender's reputation;

   (d)  No centralized intermediary is required;

   (e)  The extension is backward-compatible with MTAs that do not
        implement it.


2.  Conventions and Definitions

   The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL
   NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED",
   "MAY", and "OPTIONAL" in this document are to be interpreted as
   described in BCP 14 [RFC2119] [RFC8174] when, and only when,
   they appear in all capitals, as shown here.

   The following terms are used in this document:

   Reputation Score:  A numeric value in the range [0, 100]
      representing the receiving MTA's assessment of a sender's
      trustworthiness.  The initial score for an unknown sender
      MUST be 50 (neutral).

   Gate Threshold:  The reputation score below which economic
      challenges are issued.  The default value is 50.

   Reject Floor:  The reputation score below which messages are
      rejected without offering a payment challenge.  The default
      value is 5.

   Challenge:  A temporary rejection response (4yz) at RCPT TO
      containing a URI where payment may be submitted.

   Payment Token:  A cryptographic token binding a specific
      (MTA domain, sender address, recipient address) tuple to a
      payment obligation.

   ECONFRI:  The ESMTP service extension keyword defined by this
      document.  Pronounced "ee-con-free."


3.  ESMTP Extension

3.1.  Extension Advertisement

   An SMTP server that implements this extension MUST advertise it
   in the response to the EHLO command:

      250-ECONFRI

   The keyword MUST NOT be advertised if the server does not
   implement reputation scoring and payment challenge capabilities.

   The keyword MAY be followed by optional parameters:

      250-ECONFRI threshold=50 floor=5

   Parameters:

   threshold:  The reputation score below which challenges are
      issued.  If omitted, the default is 50.

   floor:  The reputation score below which messages are rejected
      without a challenge.  If omitted, the default is 5.

   These parameters are advisory.  The receiving MTA MAY apply
   different thresholds based on local policy.

3.2.  Extension Behavior

   When ECONFRI is advertised, the receiving MTA MAY issue a
   temporary rejection at RCPT TO for senders whose reputation
   falls below the gate threshold.

   The extension does not modify the behavior of EHLO, MAIL FROM,
   DATA, or any other SMTP command.  All challenge logic occurs
   at the RCPT TO phase.

   An MTA that does not advertise ECONFRI MUST NOT issue challenge
   responses in the format defined by this document.

   A sending MTA that does not understand ECONFRI will interpret
   the challenge as a standard 450 temporary rejection and retry
   according to its normal queue policy.  This provides backward
   compatibility.


4.  Reputation Model

4.1.  Score Computation

   The specific algorithm for computing reputation scores is a
   matter of local policy and is not specified by this document.
   However, compliant implementations MUST satisfy the following
   constraints:

   (a)  The score for an unknown sender (no prior history) MUST
        be 50.

   (b)  Scores MUST be in the range [0, 100].

   (c)  The gate threshold MUST NOT be set above 50.  This ensures
        that unknown senders are never challenged.

   (d)  Reputation MUST NOT increase as a result of payment.
        Payment grants a delivery attempt; reputation changes only
        based on post-delivery outcomes.

4.2.  Recommended Signals

   This document RECOMMENDS that reputation scores incorporate
   the following signals:

   -  IP address history (connection patterns, DNSBL presence)
   -  Sending domain history (SPF/DKIM/DMARC compliance,
      historical complaint rates)
   -  DKIM key fingerprint continuity
   -  Per-sender-address engagement history
   -  Recipient feedback (spam complaints, allowlisting)

4.3.  Reputation Decay

   Scores SHOULD decay toward 50 (neutral) over time for dormant
   identities.  The decay rate is a matter of local policy.  This
   document RECOMMENDS an exponential decay with a half-life of
   no less than 30 days and no more than 180 days.

   Scores at or below 20 SHOULD NOT decay upward.  This prevents
   confirmed bad actors from rehabilitating through inactivity.

4.4.  Reputation Binding

   Reputation SHOULD be bound to the most durable available
   identifier.  In order of preference:

   1.  DKIM public key fingerprint (the SHA-256 hash of the
       public key published in DNS for the signing selector)
   2.  DKIM signing domain (the d= tag)
   3.  Envelope sender domain
   4.  Envelope sender address
   5.  Connecting IP address

   A sending entity that rotates its DKIM key SHOULD expect its
   reputation to reset to neutral for the new key.

   Reputation MUST NOT be attributed to a domain, or to an address
   within it, unless the message carries a valid DKIM signature
   from a domain in the same organization.  SPF alone does not
   identify a domain's own mail: any customer of shared
   infrastructure that a domain's SPF record authorizes can pass
   SPF for that domain.  Mail authenticated by SPF alone is
   attributed to the envelope address qualified by the connecting
   network, and to the network.  Without this rule an attacker can
   spoof a domain into a low score, and the domain's legitimate
   users are then challenged (Section 11.8).


5.  Challenge Response Format

5.1.  Temporary Rejection

   When a sender's reputation is below the gate threshold but
   above the reject floor, the receiving MTA SHOULD respond to
   RCPT TO with:

      450 4.7.30 <SP> challenge-uri

   Where:

   -  450 is the SMTP reply code for temporary rejection
   -  4.7.30 is the enhanced status code (see Section 8)
   -  challenge-uri is an HTTPS URI where payment may be submitted.
      Its host MUST be the recipient's domain or a subdomain of it
      (see Section 11.6)

   Example:

      450 4.7.30 https://mx.example.com/econfri?t=a229c8...d2303

5.2.  Rejection Without Challenge

   When a sender's reputation is below the reject floor, the
   receiving MTA SHOULD respond with:

      450 4.7.31

   No challenge URI is provided.  The enhanced status code 4.7.31
   (see Section 8) indicates that the sender's reputation is too
   low for a challenge to be offered.

   The use of 450 (temporary) rather than 550 (permanent) is
   deliberate.  Permanent rejection would reveal whether the
   recipient address exists, creating a mailbox-existence oracle.
   Temporary rejection prevents this information leakage.

5.3.  Acceptance After Payment

   When a sender retries RCPT TO after satisfying a payment
   challenge, and the payment token has been consumed, the
   receiving MTA SHOULD respond with:

      250 2.7.30 OK

   The enhanced status code 2.7.30 indicates that the challenge
   was satisfied and the recipient is accepted for this
   transaction.


6.  Payment Verification Flow

6.1.  Challenge URI

   The challenge URI returned in the 450 response MUST use the
   HTTPS scheme.  The URI MUST contain a token parameter that
   uniquely identifies the payment obligation.

   The host of the challenge URI MUST be the domain of the
   envelope recipient or a subdomain of it.  A payer MUST verify
   this against the recipient of the message it sent, and MUST
   NOT pay a challenge whose URI fails the check.

   The structure of the URI path and additional parameters are
   at the discretion of the receiving MTA operator.  However,
   the following query parameters are RECOMMENDED:

   t:  Payment token (REQUIRED).  An opaque string identifying
      the payment obligation.

6.2.  Payment Endpoint

   The challenge URI SHOULD resolve to an HTTP endpoint that:

   (a)  On GET, returns a response with status 402 (Payment
        Required) carrying x402 [X402] payment requirements:
        -  The payment amount and asset
        -  The network and the receiver's pay-to address
        -  Token expiry time
   (b)  On POST with a valid x402 payment payload, marks the
        token as paid and returns 200 OK.

   All ECONFRI payment is an x402 token exchange from a wallet,
   whether the payer is a person (Section 6.2.2) or a sending
   service (Section 6.2.1).  A payment endpoint MUST NOT accept
   payment card or bank payments and MUST NOT collect card
   numbers or account credentials.  There are no exceptions:
   a genuine ECONFRI payment never involves entering card
   details, so any request that does is not genuine.  The asset
   and network are at the receiver's discretion among those x402
   supports.

6.2.1.  Payment by the Sending Service

   A sending service declares that it pays for its own mail by
   publishing two kinds of DNS TXT record under its MTA domain
   (the organizational domain of the DKIM signature that
   authenticated the message, the same domain the token is bound
   to, Section 7.4):

   Policy record, at "_econfri.<mta-domain>":

      v=ECONFRI1

   Key record, at "<selector>._econfri.<mta-domain>":

      v=ECONFRI1; k=ed25519; p=<base64 public key>

   "k" names the key type; "ed25519" [RFC8032] is the only type
   defined here and the default.  "p" is the 32-byte public key.
   Selectors allow keys to be rotated, as in DKIM [RFC6376].

   For a token whose MTA domain publishes a policy record, the
   endpoint MUST accept payment only in a POST signed with an
   HTTP Message Signature [RFC9421] from one of that domain's
   keys, and MUST NOT offer a person a way to pay directly.  The
   signature MUST cover at least "@method", "@target-uri" and the
   "payment-signature" field (the x402 payment), and MUST carry
   the parameters "created", "alg" ("ed25519") and "keyid".  The
   "keyid" is the key record's DNS name; the endpoint MUST refuse
   a key whose name is not under "_econfri." followed by the
   token's MTA domain, so that one service cannot pay for
   another's mail.  The endpoint SHOULD refuse a "created" more
   than 300 seconds from its own clock.  A person following the
   link from a bounce is told that the payment can only be made
   through the service that sent the message.

   A domain that publishes a policy record but no usable key
   cannot be paid for.  That is the safe failure: messages are
   held until they expire, and no one else can pay.

   Before it presents a challenge to its user, a sending service
   that has published a key MUST match the challenge to a message
   it sent for that user: it recomputes the token from the queued
   or sent message (Section 7.4).  It MUST NOT present a challenge
   it cannot match, which includes every challenge in backscatter
   and every forged one.  It presents the challenge in its own
   interface, next to the message, and pays only after its user
   confirms (Section 11.7).

6.2.2.  Direct Payment (Transitional)

   For a token whose MTA domain does not publish a payment key,
   the endpoint MAY let a person pay directly from the link in
   the bounce message.  This lets early deployments work before
   sending services support the extension.  A direct-payment
   page:

   -  MUST be served from the recipient's domain (Section 6.1);
   -  MUST show the recipient address, the time the message was
      received, the price and the token's expiry, so that the
      person can recognize a message they actually sent;
   -  MUST NOT exceed ECONFRI-MAX-PRICE (Section 11.6);
   -  MUST accept payment only by x402 from the person's own
      wallet, which shows the payee and the amount and applies
      its own limits (Section 6.2).

   Direct payment ends for each sending service when it publishes
   a payment key (Section 6.2.1).  It is part of this Experimental
   specification only, to let early deployments work; a later
   revision is expected to remove it (Section 11.8).

   The specific payment mechanisms (cryptocurrency, card payment,
   ACH, Lightning Network, etc.) are out of scope for this
   document.  The ECONFRI extension is payment-method-agnostic.

6.3.  Token Consumption

   A paid token is consumed when the sending MTA retries RCPT TO
   and the receiving MTA verifies that a valid, paid, unconsumed
   token exists for the (MTA domain, sender address, recipient
   address) tuple.

   Each token MUST be consumable exactly once.  After consumption,
   the token MUST NOT be reusable for subsequent RCPT TO attempts.


7.  Token Lifecycle

7.1.  States

   A payment token proceeds through the following states:

      pending -> paid -> consumed
                   \-> expired

   pending:   Created when the challenge is issued.  Awaiting
              payment.

   paid:      Payment has been verified.  The token may be
              consumed by a subsequent RCPT TO attempt.

   consumed:  The token has been used to authorize one RCPT TO.
              Terminal state.

   expired:   The token's expiry time has passed without payment
              or consumption.  Terminal state.

7.2.  Expiry

   Tokens MUST have an expiry time.  The default expiry SHOULD be
   24 hours from creation.  Receiving MTAs MAY configure shorter
   or longer expiry periods.

   Expired tokens in the "pending" state SHOULD be cleaned up
   periodically by the receiving MTA.

7.3.  Token Binding

   Each token MUST be bound to a specific tuple of:

   -  MTA domain (from EHLO/HELO)
   -  Envelope sender (MAIL FROM)
   -  Envelope recipient (RCPT TO)

   A token bound to one tuple MUST NOT be accepted for a
   different tuple.  This prevents token replay attacks.

7.4.  Token Generation

   The token SHOULD be generated as a cryptographic hash of the
   binding tuple:

      token = SHA-256(mta_domain || "|" || mail_from || "|"
              || rcpt_to)

   where "||" denotes concatenation.  None of the three fields can
   contain "|" (it is not valid in a domain name, and a receiving
   MTA MUST NOT issue a challenge for an address containing it),
   so the encoding is unambiguous.

   This makes the token deterministic for a given tuple, allowing
   the receiving MTA to regenerate it for verification without
   storing the token value itself (only the hash need be stored
   in the database).  It also lets the sending MTA recompute the
   token from a message in its own queue, and so confirm that a
   challenge is for mail it actually sent (Section 11.7).


8.  Enhanced Status Codes

   This document requests registration of the following enhanced
   status codes in the IANA "SMTP Enhanced Status Codes" registry:

8.1.  X.7.30 -- Economic Challenge Issued

   Code:               X.7.30
   Sample Text:        Sender verification required
   Associated basic
   status code:        450
   Description:        The receiving MTA has determined that the
                       sender's reputation is below the economic
                       challenge threshold.  A challenge URI is
                       provided where payment may be submitted to
                       obtain a single delivery attempt.  Payment
                       does not modify the sender's reputation.
   Reference:          [this document]
   Submitter:          D. Bryar
   Change controller:  IESG

8.2.  X.7.31 -- Economic Challenge Denied

   Code:               X.7.31
   Sample Text:        Sender reputation too low
   Associated basic
   status code:        450
   Description:        The receiving MTA has determined that the
                       sender's reputation is below the reject
                       floor.  No challenge is offered.  The
                       sender must improve its reputation through
                       other channels before attempting delivery
                       to this recipient.
   Reference:          [this document]
   Submitter:          D. Bryar
   Change controller:  IESG

8.3.  X.7.30 (Success) -- Economic Challenge Satisfied

   Code:               X.7.30
   Sample Text:        Challenge satisfied
   Associated basic
   status code:        250
   Description:        A previously issued economic challenge has
                       been satisfied.  The recipient address is
                       accepted for this transaction.
   Reference:          [this document]
   Submitter:          D. Bryar
   Change controller:  IESG


9.  Interaction with Existing Extensions

9.1.  STARTTLS (RFC 3207)

   Challenge URIs MUST use the HTTPS scheme.  The SMTP connection
   itself SHOULD be protected by STARTTLS, but the challenge
   mechanism does not depend on the transport encryption state of
   the SMTP session.

9.2.  SPF (RFC 7208), DKIM (RFC 6376), DMARC (RFC 7489)

   ECONFRI is complementary to authentication extensions.
   Reputation scoring SHOULD incorporate SPF, DKIM, and DMARC
   results as input signals.  A sender with valid authentication
   that nonetheless generates spam complaints will still be
   subject to economic challenges.

9.3.  ARC (RFC 8617)

   Authenticated Received Chain (ARC) results SHOULD be
   considered when computing reputation for forwarded messages
   to avoid penalizing legitimate mail forwarders.

9.4.  SIZE (RFC 1870) and 8BITMIME (RFC 6152)

   ECONFRI does not interact with message size or encoding
   extensions.  These extensions operate at DATA time; ECONFRI
   operates at RCPT TO time.

9.5.  PIPELINING (RFC 2920)

   When PIPELINING is in use, a 450 response to RCPT TO will
   be processed as part of the pipelined response stream.  The
   sending MTA MUST handle the temporary rejection per standard
   PIPELINING semantics.


10.  Implementation Considerations

10.1.  Backward Compatibility

   An MTA that does not implement ECONFRI will interpret the 450
   response as a standard temporary rejection and retry according
   to its queue configuration.  The challenge URI in the response
   text is ignored.  This provides full backward compatibility:

   -  The message is queued for retry
   -  After the MTA's retry limit is reached, a bounce is
      generated to the sender
   -  A human reading the bounce message can follow the
      challenge URI and, while their sending service does not
      support this extension, pay directly (Section 6.2.2)

   This degraded mode is intentional.  The system is designed to
   work without universal adoption.

10.2.  Mailbox Existence Oracles

   Receiving MTAs MUST NOT use different response codes for valid
   and invalid recipients when reputation-based challenges are
   active.  Both valid and invalid recipients MUST receive the
   same 450 response.  This prevents the economic challenge
   mechanism from being used as a mailbox-existence oracle.

10.3.  Resource Exhaustion

   The payment endpoint SHOULD implement rate limiting to prevent
   denial-of-service attacks against the challenge verification
   infrastructure.

10.4.  Database Requirements

   The receiving MTA MUST maintain persistent state for:

   -  Reputation scores (per sender, domain, IP, and composite)
   -  Payment tokens (pending, paid, consumed, expired)
   -  Feedback events (post-delivery outcome tracking)

   The specific storage mechanism is not specified by this
   document.


11.  Security Considerations

11.1.  Payment Token Theft

   If a payment token is intercepted, an attacker could consume
   it before the legitimate payer.  Tokens SHOULD be transmitted
   only over HTTPS.  The challenge URI MUST use the HTTPS scheme.

11.2.  Reputation Manipulation

   An attacker could attempt to lower a legitimate sender's
   reputation by forging negative feedback.  Receiving MTAs
   SHOULD validate that feedback events correspond to actually
   delivered messages and are generated by authenticated
   recipients.

11.3.  Challenge Flooding

   An attacker could trigger large numbers of challenge responses
   to overwhelm the payment endpoint.  The receiving MTA SHOULD
   rate-limit challenge generation per source IP.

11.4.  Economic Denial of Service

   An attacker could pay to deliver messages solely to generate
   spam complaints and lower a target sender's reputation.  This
   attack is expensive (the attacker must pay the gate fee for
   each message) and SHOULD be mitigated by requiring that
   reputation decreases from complaints are proportional to the
   sender's actual sending volume, not individual events.

11.5.  Privacy

   Reputation scores are maintained per-sender and per-domain.
   Receiving MTAs SHOULD NOT share reputation scores with third
   parties without explicit consent.  The challenge URI SHOULD
   NOT embed the recipient address in plaintext.

11.6.  Payment-Request Fraud

   Requests for small payments are an established fraud lure
   (for example, text messages claiming unpaid road tolls), and
   forged delivery-failure notices are a common phishing pretext.
   An attacker does not need ECONFRI to send "your message was
   rejected; pay to deliver it".  The risk is that ECONFRI makes
   such a request look normal.  The following rules make every
   genuine challenge distinguishable from a forged one:

   (a)  A receiving MTA MUST NOT send a payment request as an
        email message: no auto-reply, no notification, and no
        delivery status notification of its own.  A challenge
        exists only in the SMTP reply to a transaction the
        sending MTA initiated.  Any email message presenting
        itself as an ECONFRI payment request from a receiving
        domain is therefore not genuine.

   (b)  A receiving MTA MUST NOT ask a recipient to pay for mail
        addressed to them.  Payment is only ever requested of the
        sender.

   (c)  A receiving MTA MUST NOT issue a challenge unless the
        envelope sender is authenticated: SPF [RFC7208] passes for
        the MAIL FROM domain, and the message carries a valid DKIM
        signature from a domain in the MAIL FROM domain's
        organization.  SPF alone is not enough, because it can
        pass for anyone on shared infrastructure the domain's SPF
        record authorizes.  Otherwise the challenge would be
        carried in a bounce to whatever return path the client
        supplied, turning the receiver into a source of genuine
        payment requests sent to bystanders.  Such messages
        receive the 4.7.31 response instead.

   (d)  The challenge URI host MUST be within the recipient's
        domain (Section 6.1), so a request pointing anywhere else
        is not genuine.

   (e)  A challenge MUST NOT exceed ECONFRI-MAX-PRICE, defined as
        1 USD or its equivalent at the time of the challenge.  A
        payer MUST refuse a larger challenge.  A request for more
        than this is not genuine.

11.7.  Payer Requirements

   An agent that pays challenges automatically (an MTA, a mail
   provider, or a wallet) MUST:

   -  pay only challenges it received in an SMTP reply to its own
      transaction, or found in a delivery status notification it
      generated itself, and never a challenge found in the
      content of an inbound message;

   -  recompute the token from the queued message (Section 7.4)
      and refuse a challenge whose token does not match;

   -  apply the checks in Section 11.6 (d) and (e).

   It SHOULD enforce per-recipient-domain and per-period spending
   limits, SHOULD ask a person before paying a recipient domain
   for the first time, and MUST NOT pay automatically for
   auto-generated mail (Auto-Submitted [RFC3834] other than "no",
   delivery status notifications, and list traffic).  Providers
   SHOULD present a challenge to their user in their own
   interface rather than as a bare link in a bounce.

   A sending service that has published a payment key (Section
   6.2.1) MUST obtain its user's confirmation in its own
   interface before paying a challenge for that user's message,
   except where the user has configured automatic payment within
   limits.  For that service's users, the service's interface,
   not a link in a message, is the only place to pay.

11.8.  Toll Receivers and Bounce Amplification

   A receiving domain sets its own prices.  A malicious operator,
   or an attacker who has taken over a legitimate domain's
   configuration, can place every sender in the challenge band.
   Every message sent to that domain then produces a genuine,
   authenticated bounce from the sender's own provider, carrying
   a payment request whose URI passes the check in Section 6.1.
   If the domain is widely written to (a published support
   address, a sign-up flow, a compromised popular domain), this
   becomes large-scale payment solicitation delivered through
   legitimate mail systems.

   The price ceiling bounds the loss per message, and the payer
   requirements in Section 11.7 bound it per user.  In addition:

   -  A receiving MTA SHOULD NOT challenge a sender that passes
      DMARC [RFC7489] and of which it holds no negative history.
      An honest receiver can always meet this, so a provider
      that sees authenticated first contacts being challenged
      has evidence of a toll receiver.

   -  Sending providers SHOULD track the share of their users'
      authenticated mail that each receiving domain challenges,
      and SHOULD stop presenting, or warn about, challenges from
      domains whose rate is anomalous.

   -  Receiving operators SHOULD monitor their own challenge rate
      and alert on sudden changes, which may indicate a
      compromised configuration.

   A modelling study of these attacks (forged notices, toll
   receivers with organic and spoofed traffic, honest receivers
   abused for backscatter, and reputation poisoning) found that
   receiver-side rules (Sections 4.4 and 11.6) remove the attacks
   that use honest receivers, but only payment through the sending
   service's own interface (Sections 6.2.1 and 11.7) removes the
   advantage a toll receiver gains from genuine bounces.

   The study cannot predict adoption, so the deployment guidance
   does not depend on it.  The added risk comes from a genuine
   flow that teaches people to enter payment details on a page
   reached from a bounce, and from bounces that no one checks
   against sent mail.  Accordingly:

   -  No ECONFRI payment, direct or by a sending service, uses
      card or bank rails or collects card details (Section 6.2).
      All payment is an x402 token exchange from a wallet, at
      every stage.

   -  The sending-service side (Section 6.2.1) SHOULD be
      implemented and available before this extension is
      promoted for wide receiver deployment.

   -  Sending services SHOULD publish a payment key and match
      challenges to sent mail as soon as challenges appear in
      their users' bounces.

   -  Implementations SHOULD stop offering direct payment if
      forged ECONFRI payment requests are observed in use.

   Measured validation is future work.


12.  IANA Considerations

12.1.  SMTP Service Extension Registration

   This document requests registration of the following SMTP
   service extension:

   Keyword:            ECONFRI
   Description:        Economic Friction
   Reference:          [this document]
   Parameters:         threshold, floor (both optional)
   Additional verbs:   none
   Added behavior:     450 responses at RCPT TO with challenge
                       URIs for senders below reputation threshold

12.2.  SMTP Enhanced Status Code Registration

   This document requests registration of three enhanced status
   codes as specified in Section 8.

12.3.  Well-Known URI Registration

   This document requests registration of the following
   well-known URI:

   URI suffix:         econfri
   Change controller:  IETF
   Reference:          [this document]
   Related information: The /.well-known/econfri endpoint MAY
                       be used for ECONFRI capability discovery
                       and metadata publication.


13.  References

13.1.  Normative References

   [RFC2119]  Bradner, S., "Key words for use in RFCs to Indicate
              Requirement Levels", BCP 14, RFC 2119,
              DOI 10.17487/RFC2119, March 1997.

   [RFC3463]  Vaudreuil, G., "Enhanced Mail System Status Codes",
              RFC 3463, DOI 10.17487/RFC3463, January 2003.

   [RFC3834]  Moore, K., "Recommendations for Automatic Responses to
              Electronic Mail", RFC 3834, DOI 10.17487/RFC3834, August 2004.

   [RFC5248]  Hansen, T. and J. Klensin, "A Registry for SMTP
              Enhanced Mail System Status Codes", BCP 138,
              RFC 5248, DOI 10.17487/RFC5248, June 2008.

   [RFC5321]  Klensin, J., "Simple Mail Transfer Protocol",
              RFC 5321, DOI 10.17487/RFC5321, October 2008.

   [RFC7208]  Kitterman, S., "Sender Policy Framework (SPF) for
              Authorizing Use of Domains in Email, Version 1",
              RFC 7208, DOI 10.17487/RFC7208, April 2014.

   [RFC8032]  Josefsson, S. and I. Liusvaara, "Edwards-Curve Digital
              Signature Algorithm (EdDSA)", RFC 8032,
              DOI 10.17487/RFC8032, January 2017,
              <https://www.rfc-editor.org/info/rfc8032>.

   [RFC8174]  Leiba, B., "Ambiguity of Uppercase vs Lowercase in
              RFC 2119 Key Words", BCP 14, RFC 8174,
              DOI 10.17487/RFC8174, May 2017.

13.2.  Informative References

   [RFC1870]  Klensin, J., Freed, N., and K. Moore, "SMTP Service
              Extension for Message Size Declaration", STD 10,
              RFC 1870, DOI 10.17487/RFC1870, November 1995.

   [RFC2920]  Freed, N., "SMTP Service Extension for Command
              Pipelining", STD 60, RFC 2920,
              DOI 10.17487/RFC2920, September 2000.

   [RFC3207]  Hoffman, P., "SMTP Service Extension for Secure SMTP
              over Transport Layer Security", RFC 3207,
              DOI 10.17487/RFC3207, February 2002.

   [RFC6152]  Klensin, J., Freed, N., Rose, M., and D. Crocker,
              "SMTP Service Extension for 8-bit MIME Transport",
              STD 71, RFC 6152, DOI 10.17487/RFC6152, March 2011.

   [RFC6376]  Crocker, D., Ed., Hansen, T., Ed., and M. Kucherawy,
              Ed., "DomainKeys Identified Mail (DKIM) Signatures",
              STD 76, RFC 6376, DOI 10.17487/RFC6376,
              September 2011.

   [RFC7489]  Kucherawy, M. and E. Zwicky, "Domain-based Message
              Authentication, Reporting, and Conformance (DMARC)",
              RFC 7489, DOI 10.17487/RFC7489, March 2015.

   [RFC8617]  Andersen, K., Long, B., Blank, S., Ed., and
              M. Kucherawy, Ed., "The Authenticated Received
              Chain (ARC) Protocol", RFC 8617,
              DOI 10.17487/RFC8617, July 2019.

   [RFC9110]  Fielding, R., Ed., Nottingham, M., Ed., and
              J. Reschke, Ed., "HTTP Semantics", STD 97,
              RFC 9110, DOI 10.17487/RFC9110, June 2022.

   [RFC9421]  Backman, A., Ed., Richer, J., Ed., and M. Sporny,
              "HTTP Message Signatures", RFC 9421,
              DOI 10.17487/RFC9421, February 2024.

   [X402]     x402 Foundation, "x402: An open protocol for internet-
              native payments", <https://www.x402.org/>.

   [HASHCASH] Back, A., "Hashcash - A Denial of Service
              Counter-Measure", August 2002,
              <http://www.hashcash.org/hashcash.pdf>.

   [GOODMAIL] DMNews, "Goodmail Systems to Shut Down This Month",
              February 2011.

   [RAO2012]  Rao, J.M. and Reiley, D.H., "The Economics of
              Spam", Journal of Economic Perspectives, Vol. 26,
              No. 3, pp. 87-110, Summer 2012.

   [DWORK1992] Dwork, C. and Naor, M., "Pricing via Processing
              or Combatting Junk Mail", CRYPTO '92, Lecture Notes
              in Computer Science, vol. 740, pp. 139-147,
              Springer, 1992.


Appendix A.  Example Sessions

A.1.  Unknown Sender (Accepted)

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

A.2.  Low-Reputation Sender (Challenged)

      S: 220 mx.example.com ESMTP cloud-smtp
      C: EHLO mail.spammer.net
      S: 250-mx.example.com
      S: 250-ECONFRI threshold=50 floor=5
      S: 250 ENHANCEDSTATUSCODES
      C: MAIL FROM:<offers@spammer.net>
      S: 250 2.1.0 OK
      C: RCPT TO:<alice@example.com>
      S: 450 4.7.30 https://mx.example.com/econfri?t=a229c8d2303
      C: QUIT
      S: 221 2.0.0 Bye

      [Human visits URL, pays $0.000631 (score 40), token marked as paid]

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

A.3.  Very Low Reputation (Rejected Without Challenge)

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


Appendix B.  Cost Function Reference

   This appendix provides a RECOMMENDED cost function for
   computing payment amounts.  Implementations MAY use any
   cost function that satisfies the constraints in Section 4.

   The recommended function is:

      cost = max(minUnit, baseCost * exp(exponent * (1 - score / threshold)))

   Where:
      baseCost  = 0.0001  (USD)
      exponent  = 9.21    (ln 10000; cost at score 0 = 10000 * baseCost)
      threshold = 50
      minUnit   = 0.000001  (USD; amounts are rounded up to this unit)
      score     = sender's current reputation score

   This produces:

      Score 49:  $0.000121
      Score 45:  $0.000252
      Score 40:  $0.000631
      Score 30:  $0.003981
      Score 20:  $0.025114
      Score 10:  $0.158447
      Score  5:  $0.397986
      Score  0:  $0.999660

   Amounts MUST NOT be rounded down to a currency unit larger than
   the minimum unit; rounding to whole cents, for example, would
   make the gate free for scores near the threshold.

   The convex shape ensures that minor reputation infractions
   incur nominal cost while persistent abuse becomes rapidly
   prohibitive.


Author's Address

   Daniel Bryar
   Independent

   Email: dbryar@gmail.com
   URI:   https://github.com/dbryar/cloud-smtp
```
