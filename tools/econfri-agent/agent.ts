#!/usr/bin/env bun
// Reference ECONFRI sending agent (draft 6.2.1, proposal-validation H6). Testnet only.
//
// It behaves as an ECONFRI-aware sending service:
//   1. signs its mail (DKIM) and keeps a copy in its own queue;
//   2. delivers by SMTP straight to the recipient's MX and reads the reply itself;
//   3. on `ECONFRI 402`, recomputes the token from the queued message and refuses any
//      challenge it can't match (forged, or backscatter for mail it never sent);
//   4. shows the challenge to its user and pays only after they confirm, by x402 from the
//      service's wallet, in a request signed with the key it publishes under _econfri;
//   5. can resend afterwards, which the receiver must accept once and drop as a duplicate.
//
//   bun agent.ts send --to test@example.org [--subject s] [--yes] [--resend] [--max-usd 0.01]
//   bun agent.ts check-bounce <file>       match a bounce (DSN text) against the queue
//   bun agent.ts check-request <file>      also fetch the 402 and run the five signed-request
//                                          checks (draft "Signed Payment Request"), without paying
//   bun agent.ts pay-unsigned <pay-url>    negative test: x402 payment without a signature
//
// Keys come from a JSON file outside the repo (--keys, default ../../.local/econfri-agent.json).

import { createHash, createPrivateKey, createPublicKey, randomBytes, sign, verify } from "node:crypto";
import { resolveMx, resolveTxt } from "node:dns/promises";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { createInterface } from "node:readline/promises";
import { connect as tlsConnect, type TLSSocket } from "node:tls";
import { dkimSign } from "mailauth/lib/dkim/sign.js";
import { privateKeyToAccount } from "viem/accounts";

// ---------- arguments and configuration ----------

const argv = Bun.argv.slice(2);
const cmd = argv[0];
const flag = (name: string) => argv.includes(`--${name}`);
const opt = (name: string, dflt?: string) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : dflt;
};
const here = new URL(".", import.meta.url).pathname;
const keysPath = opt("keys", `${here}../../.local/econfri-agent.json`)!;
const queueDir = opt("queue", `${here}../../.local/agent-queue`)!;

type Keys = {
  domain: string; // the sending host's domain (DKIM d=, envelope domain)
  orgDomain: string; // its organizational domain: the token's MTA domain
  selector: string;
  dkimPrivatePem: string;
  econfriPrivatePem: string;
  walletPrivateKey: `0x${string}`;
  walletAddress: string;
};
const keys: Keys = JSON.parse(readFileSync(keysPath, "utf8"));
const mailFrom = `agent@${keys.domain}`;
const maxUsd = Number(opt("max-usd", "0.01"));

type Queued = { id: string; rcpt: string; subject: string; messageId: string; token: string; file: string; status: string };

const log = (...a: unknown[]) => console.log(new Date().toISOString().slice(11, 19), ...a);

// ---------- ECONFRI token (draft 7.4) ----------

const tokenFor = (rcpt: string) =>
  createHash("sha256").update(`${keys.orgDomain.toLowerCase()}|${mailFrom.toLowerCase()}|${rcpt.toLowerCase()}`).digest("hex");

/// `ECONFRI 402 price=<p> USD token=<hex> pay=<url>` anywhere in an SMTP reply or DSN.
function parse402(text: string) {
  const flat = text.replace(/\r?\n[ \t]*/g, " ");
  const m = flat.match(/ECONFRI 402 price=([0-9.]+) USD token=([0-9a-f]{64}) pay=(\S+?)[.,]?(?:\s|$)/);
  if (!m) return null;
  const c = flat.slice(m.index!).match(/\bc=([A-Za-z0-9_-]{43})\b/);
  return { price: Number(m[1]), token: m[2], pay: m[3], c: c?.[1] };
}

// ---------- receiver policy and signed payment request (draft 6.4, 6.5) ----------

type Policy = { pay: [string, string][]; maxMusd: number; selectors: string[]; testing: boolean };
const MAX_PRICE_MUSD = 1_000_000;
/// Known test networks (CAIP-2). Anything else counts as a main network.
const TESTNETS = new Set([
  "eip155:84532", "eip155:11155111", "eip155:421614", "eip155:11155420", "eip155:80002", "eip155:43113",
  "solana:EtWTRABZaYq6iMfeYKouRu166VU2xqa1", "solana:4uhcVJyU9pJkvQyS88uRDiswHXSammHg",
]);

const musd = (s: string) => {
  const [w, f = ""] = s.trim().split(".");
  return Number(w || "0") * 1_000_000 + Number((f + "000000").slice(0, 6));
};

function parsePolicy(txt: string): Policy | null {
  const tags = txt.split(";").map((t) => t.split("=")).filter((t) => t.length >= 2).map(([k, ...v]) => [k.trim(), v.join("=").replace(/\s+/g, "")]);
  if (tags[0]?.[0] !== "v" || tags[0][1] !== "ECONFRI1") return null;
  const p: Policy = { pay: [], maxMusd: MAX_PRICE_MUSD, selectors: [], testing: false };
  for (const [k, v] of tags.slice(1)) {
    if (k === "pay") p.pay = v.split(",").map((e) => { const i = e.lastIndexOf(":"); return [e.slice(0, i), e.slice(i + 1)] as [string, string]; });
    if (k === "max") p.maxMusd = Math.min(musd(v), MAX_PRICE_MUSD);
    if (k === "s") p.selectors = v.split(",");
    if (k === "t") p.testing = v === "y";
  }
  return p;
}

const txt = async (name: string) => (await resolveTxt(name)).map((r) => r.join(""));
const cachePath = () => `${queueDir}/policy-cache.json`;
const SIGNED_TTL_MS = 30 * 86_400_000;

/// The domain's policy record. A domain seen with `s=` in the last 30 days stays signed
/// if the lookup fails (SERVFAIL, timeout), so disrupting DNS can't remove the check.
async function policyFor(domain: string): Promise<{ policy: Policy | null; signed: boolean }> {
  let cache: Record<string, number> = {};
  try { cache = JSON.parse(readFileSync(cachePath(), "utf8")); } catch {}
  const cachedSigned = (cache[domain] ?? 0) > Date.now() - SIGNED_TTL_MS;
  let records: string[];
  try {
    records = await txt(`_econfri-pay.${domain}`);
  } catch (e) {
    const code = (e as { code?: string }).code;
    if (code === "ENOTFOUND" || code === "ENODATA") records = [];
    else return { policy: null, signed: cachedSigned };
  }
  const policy = records.map(parsePolicy).find(Boolean) ?? null;
  if (policy?.selectors.length) {
    cache[domain] = Date.now();
    mkdirSync(queueDir, { recursive: true });
    writeFileSync(cachePath(), JSON.stringify(cache, null, 2));
  }
  return { policy, signed: Boolean(policy?.selectors.length) || cachedSigned };
}

const b64url = (b: string) => Buffer.from(b, "base64url");
const midOf = (messageId: string) => createHash("sha256").update(messageId.trim()).digest("hex");
const challengeOf = (cv: string) => createHash("sha256").update(cv).digest("base64url");

type Requirements = { network: string; payTo: string; amount: string; extra: Record<string, unknown> };

/// The five checks. Returns the failures (empty when the request may be paid).
async function checkRequest(req: Requirements, ch: { token: string; c?: string }, rcpt: string): Promise<{ failures: string[]; testing: boolean; signed: boolean }> {
  const domain = rcpt.split("@")[1].toLowerCase();
  const { policy, signed } = await policyFor(domain);
  const jws = req.extra?.econfriRequest as string | undefined;
  if (!signed) return { failures: [], testing: false, signed: false };
  const failures: string[] = [];
  const testing = policy?.testing ?? false;
  if (!policy) failures.push("policy record unavailable for a domain that signs");
  if (!jws) return { failures: [...failures, "unsigned payment request from a domain that signs"], testing, signed };
  const [h, c, sig] = jws.split(".");
  const header = JSON.parse(b64url(h).toString());
  const claims = JSON.parse(b64url(c).toString());
  // (1) signature, with the key <kid>._econfri-pay.<iss>, and iss is rcpt's domain.
  if (header.alg !== "EdDSA") failures.push(`(1) alg ${header.alg}, not EdDSA`);
  if (String(claims.iss).toLowerCase() !== String(claims.rcpt).split("@")[1]?.toLowerCase() || claims.iss.toLowerCase() !== domain) {
    failures.push(`(1) iss ${claims.iss} isn't the recipient's domain ${domain}`);
  }
  if (policy && !policy.selectors.includes(header.kid)) failures.push(`(1) kid ${header.kid} isn't in the record's s=`);
  try {
    const rec = (await txt(`${header.kid}._econfri-pay.${domain}`)).find((r) => /^\s*v=ECONFRI1/.test(r)) ?? "";
    const p = rec.match(/\bp=([A-Za-z0-9+/=\s]+)/)?.[1]?.replace(/\s+/g, "");
    if (!p) throw new Error("no key");
    const key = createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: Buffer.from(p, "base64").toString("base64url") }, format: "jwk" });
    if (!verify(null, Buffer.from(`${h}.${c}`), key, b64url(sig))) failures.push("(1) signature doesn't verify");
  } catch {
    failures.push(`(1) no usable key at ${header.kid}._econfri-pay.${domain}`);
  }
  // (2) the verifier hashes to the c= we saw.
  if (!ch.c) failures.push("(2) no c= in the reply or bounce");
  else if (challengeOf(claims.cv) !== ch.c) failures.push("(2) cv doesn't hash to the c= we saw");
  // (3) the token and every Message-ID are mail we sent.
  const ours = new Set(allQueued().filter((q) => q.token === ch.token).map((q) => midOf(q.messageId)));
  if (claims.tok !== ch.token) failures.push("(3) tok isn't the token in the challenge");
  for (const it of claims.items ?? []) if (!ours.has(it.mid)) failures.push(`(3) item ${String(it.mid).slice(0, 12)}… isn't mail we sent`);
  if (!claims.items?.length) failures.push("(3) no items");
  // (4) payee and amount: as signed, in the record, and within max.
  if (req.network !== claims.net || req.payTo.toLowerCase() !== String(claims.payTo).toLowerCase()) failures.push("(4) the transfer's payee isn't the signed payTo");
  if (policy && !policy.pay.some(([n, a]) => n === claims.net && a.toLowerCase() === String(claims.payTo).toLowerCase())) failures.push("(4) the signed payTo isn't in the policy record");
  if (Number(req.amount) > musd(claims.amt)) failures.push("(4) the transfer is more than the signed amt");
  if (policy && musd(claims.amt) > policy.maxMusd) failures.push("(4) amt is above the record's max");
  // (5) not expired.
  if (claims.exp <= Math.floor(Date.now() / 1000)) failures.push("(5) expired");
  return { failures, testing, signed };
}

// ---------- queue ----------

function saveQueued(q: Queued) {
  mkdirSync(queueDir, { recursive: true });
  writeFileSync(`${queueDir}/${q.id}.json`, JSON.stringify(q, null, 2));
}
function allQueued(): Queued[] {
  try {
    return readdirSync(queueDir).filter((f) => f.endsWith(".json")).map((f) => JSON.parse(readFileSync(`${queueDir}/${f}`, "utf8")));
  } catch {
    return [];
  }
}

/// Draft 6.2.1 / 11.7: only a challenge for mail we sent, to that recipient, is ours.
function match(ch: { token: string; pay: string }, rcpt?: string): { ok: true; q: Queued } | { ok: false; why: string } {
  const candidates = allQueued().filter((q) => (rcpt ? q.rcpt === rcpt : true) && q.token === ch.token);
  if (!candidates.length) return { ok: false, why: "no queued message of ours has this token (forged or backscatter)" };
  const q = candidates[candidates.length - 1];
  const rcptDomain = q.rcpt.split("@")[1].toLowerCase();
  let host = "";
  try {
    host = new URL(ch.pay).hostname.toLowerCase();
  } catch {
    return { ok: false, why: "pay link is not a URL" };
  }
  if (host !== rcptDomain && !host.endsWith(`.${rcptDomain}`)) {
    return { ok: false, why: `pay link host ${host} is not under the recipient's domain ${rcptDomain}` };
  }
  return { ok: true, q };
}

// ---------- message ----------

async function compose(rcpt: string, subject: string) {
  const messageId = `<${randomBytes(12).toString("hex")}@${keys.domain}>`;
  const body = `This message was sent by the ECONFRI reference agent (H6).\r\nSent ${new Date().toISOString()}.\r\n`;
  const unsigned =
    `From: ECONFRI agent <${mailFrom}>\r\nTo: <${rcpt}>\r\nSubject: ${subject}\r\nDate: ${new Date().toUTCString()}\r\n` +
    `Message-ID: ${messageId}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n${body}`;
  const signed = await dkimSign(unsigned, {
    canonicalization: "relaxed/relaxed",
    signatureData: [{ signingDomain: keys.domain, selector: keys.selector, privateKey: keys.dkimPrivatePem }],
  });
  if (signed.errors?.length) throw new Error(`DKIM: ${JSON.stringify(signed.errors)}`);
  return { raw: signed.signatures + unsigned, messageId };
}

// ---------- SMTP ----------

class Smtp {
  private buf = "";
  private waiting: ((r: { code: number; text: string }) => void) | null = null;
  constructor(private sock: Socket | TLSSocket) {
    this.attach(sock);
  }
  private attach(s: Socket | TLSSocket) {
    s.setEncoding("utf8");
    s.on("data", (d: string) => {
      this.buf += d;
      this.pump();
    });
  }
  private pump() {
    const lines = this.buf.split("\r\n");
    for (let i = 0; i < lines.length - 1; i++) {
      if (/^\d{3} /.test(lines[i]) && this.waiting) {
        const reply = lines.slice(0, i + 1);
        this.buf = lines.slice(i + 1).join("\r\n");
        const w = this.waiting;
        this.waiting = null;
        w({ code: Number(lines[i].slice(0, 3)), text: reply.join("\n") });
        return;
      }
    }
  }
  read() {
    return new Promise<{ code: number; text: string }>((res) => {
      this.waiting = res;
      this.pump();
    });
  }
  async cmd(line: string) {
    this.sock.write(`${line}\r\n`);
    return this.read();
  }
  async starttls(host: string) {
    const r = await this.cmd("STARTTLS");
    if (r.code !== 220) return false;
    this.sock.removeAllListeners("data");
    this.sock = await new Promise<TLSSocket>((res, rej) => {
      const t = tlsConnect({ socket: this.sock as Socket, servername: host }, () => res(t));
      t.on("error", rej);
    });
    this.buf = "";
    this.attach(this.sock);
    return true;
  }
  write(s: string) {
    this.sock.write(s);
  }
  close() {
    this.sock.end();
  }
}

/// Delivers `raw` to `rcpt` and returns the final reply (end of DATA, or the first refusal).
async function deliver(rcpt: string, raw: string) {
  const domain = rcpt.split("@")[1];
  const mx = (await resolveMx(domain)).sort((a, b) => a.priority - b.priority)[0].exchange;
  const sock = await new Promise<Socket>((res, rej) => {
    const s = connect(25, mx, () => res(s));
    s.on("error", rej);
    s.setTimeout(60_000, () => s.destroy(new Error("SMTP timeout")));
  });
  const c = new Smtp(sock);
  try {
    await c.read(); // banner
    let ehlo = await c.cmd(`EHLO ${keys.domain}`);
    if (/STARTTLS/i.test(ehlo.text) && (await c.starttls(mx))) ehlo = await c.cmd(`EHLO ${keys.domain}`);
    for (const line of [`MAIL FROM:<${mailFrom}>`, `RCPT TO:<${rcpt}>`, "DATA"]) {
      const r = await c.cmd(line);
      if (r.code >= 400) return { mx, ...r };
    }
    const data = raw.replace(/\r?\n/g, "\r\n").replace(/^\./gm, "..");
    c.write(`${data}${data.endsWith("\r\n") ? "" : "\r\n"}.\r\n`);
    const r = await c.read();
    await c.cmd("QUIT").catch(() => {});
    return { mx, ...r };
  } finally {
    c.close();
  }
}

// ---------- payment (x402 v2 + RFC 9421) ----------

const b64 = (s: string | Uint8Array) => Buffer.from(s).toString("base64");

async function quote(payUrl: string) {
  const r = await fetch(payUrl, { headers: { Accept: "application/json" } });
  const header = r.headers.get("PAYMENT-REQUIRED");
  if (r.status !== 402 || !header) throw new Error(`expected a 402 with PAYMENT-REQUIRED, got ${r.status}: ${await r.text()}`);
  const required = JSON.parse(Buffer.from(header, "base64").toString());
  return { required, req: required.accepts[0] };
}

/// Runs the signed-request checks and throws on a failure, unless the domain is testing.
async function mustPass(req: Requirements, ch: { token: string; c?: string }, rcpt: string) {
  // t=y means test-network payment only: refused outright, testing or not.
  const { policy } = await policyFor(rcpt.split("@")[1].toLowerCase());
  if (policy?.testing && !TESTNETS.has(req.network)) throw new Error(`refusing to pay: the receiver is testing (t=y) but asks for ${req.network}, not a test network`);
  const r = await checkRequest(req, ch, rcpt);
  if (!r.signed) return log("receiver doesn't sign its payment requests: token and link checks only");
  if (!r.failures.length) return log("signed payment request: all five checks pass");
  for (const f of r.failures) log(`check failed: ${f}`);
  if (r.testing) return log("receiver is testing (t=y): reporting, not refusing");
  throw new Error("refusing to pay: the signed payment request failed its checks");
}

async function pay(payUrl: string, signed: boolean, ch?: { token: string; c?: string }, rcpt?: string) {
  const { required, req } = await quote(payUrl);
  if (ch && rcpt) await mustPass(req, ch, rcpt);
  const usd = Number(req.amount) / 1e6;
  if (usd > maxUsd) throw new Error(`asks ${usd} USDC, above this agent's limit of ${maxUsd}`);

  const account = privateKeyToAccount(keys.walletPrivateKey);
  const now = Math.floor(Date.now() / 1000);
  const authorization = {
    from: account.address,
    to: req.payTo,
    value: req.amount,
    validAfter: String(now - 600),
    validBefore: String(now + req.maxTimeoutSeconds),
    nonce: `0x${randomBytes(32).toString("hex")}` as `0x${string}`,
  };
  const signature = await account.signTypedData({
    domain: { name: req.extra.name, version: req.extra.version, chainId: Number(req.network.split(":")[1]), verifyingContract: req.asset },
    types: {
      TransferWithAuthorization: [
        { name: "from", type: "address" },
        { name: "to", type: "address" },
        { name: "value", type: "uint256" },
        { name: "validAfter", type: "uint256" },
        { name: "validBefore", type: "uint256" },
        { name: "nonce", type: "bytes32" },
      ],
    },
    primaryType: "TransferWithAuthorization",
    message: {
      ...authorization,
      value: BigInt(authorization.value),
      validAfter: BigInt(authorization.validAfter),
      validBefore: BigInt(authorization.validBefore),
    },
  });
  const paymentSignature = b64(JSON.stringify({ x402Version: 2, resource: required.resource, accepted: req, payload: { signature, authorization } }));

  const target = `${payUrl.replace(/\/$/, "")}/pay`;
  const headers: Record<string, string> = { "PAYMENT-SIGNATURE": paymentSignature };
  if (signed) {
    const params = `("@method" "@target-uri" "payment-signature");created=${now};keyid="${keys.selector}._econfri.${keys.orgDomain}";alg="ed25519"`;
    const base = [`"@method": POST`, `"@target-uri": ${target}`, `"payment-signature": ${paymentSignature}`, `"@signature-params": ${params}`].join("\n");
    const sig = sign(null, Buffer.from(base), createPrivateKey(keys.econfriPrivatePem));
    headers["Signature-Input"] = `sig1=${params}`;
    headers["Signature"] = `sig1=:${sig.toString("base64")}:`;
  }
  const started = Date.now();
  const r = await fetch(target, { method: "POST", headers });
  return { status: r.status, body: await r.json().catch(() => ({})), ms: Date.now() - started, usd };
}

// ---------- commands ----------

async function confirm(question: string) {
  if (flag("yes")) return true;
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  const a = await rl.question(`${question} [y/N] `);
  rl.close();
  return /^y/i.test(a.trim());
}

async function send() {
  const rcpt = opt("to")?.toLowerCase();
  if (!rcpt) throw new Error("--to is required");
  const subject = opt("subject", `ECONFRI H6 ${new Date().toISOString()}`)!;
  const { raw, messageId } = await compose(rcpt, subject);
  const id = createHash("sha256").update(messageId).digest("hex").slice(0, 16);
  const q: Queued = { id, rcpt, subject, messageId, token: tokenFor(rcpt), file: `${queueDir}/${id}.eml`, status: "queued" };
  mkdirSync(queueDir, { recursive: true });
  writeFileSync(q.file, raw);
  saveQueued(q);
  log(`queued ${messageId} to ${rcpt}; expected token ${q.token.slice(0, 12)}…`);

  for (let attempt = 1; attempt <= 4; attempt++) {
    const r = await deliver(rcpt, raw);
    log(`attempt ${attempt} via ${r.mx}: ${r.text.split("\n").pop()}`);
    if (r.code < 300) {
      q.status = "delivered";
      saveQueued(q);
      return;
    }
    if (r.code >= 400 && r.code < 500) {
      log("temporary failure (greylisting?): retrying in 75 s");
      await Bun.sleep(75_000);
      continue;
    }
    const ch = parse402(r.text);
    if (!ch) {
      q.status = "refused";
      saveQueued(q);
      log("permanent refusal, not an ECONFRI challenge");
      return;
    }
    const m = match(ch, rcpt);
    if (!m.ok) {
      log(`REFUSING challenge: ${m.why}`);
      return;
    }
    q.status = "challenged";
    saveQueued(q);
    log(`challenge matches our message ${messageId}: ${ch.price} USD, pay at ${ch.pay}`);
    if (!(await confirm(`Pay ${ch.price} USDC so "${subject}" is delivered to ${rcpt}?`))) {
      log("not paid (user declined)");
      return;
    }
    const p = await pay(ch.pay, !flag("unsigned"), ch, rcpt);
    log(`payment: HTTP ${p.status} in ${p.ms} ms`, JSON.stringify(p.body));
    if (p.status !== 200) return;
    q.status = "paid";
    saveQueued(q);
    if (flag("resend")) {
      // An MTA retrying from its queue after paying: the receiver must not deliver twice.
      await Bun.sleep(3_000);
      const again = await deliver(rcpt, raw);
      log(`resend after payment: ${again.text.split("\n").pop()}`);
    }
    return;
  }
}

async function checkBounce() {
  const file = argv[1];
  if (!file) throw new Error("usage: check-bounce <file>");
  const ch = parse402(readFileSync(file, "utf8"));
  if (!ch) return log("no ECONFRI 402 in that text");
  const m = match(ch);
  log(m.ok ? `MATCH: our message ${m.q.messageId} to ${m.q.rcpt}; would offer to pay ${ch.price} USD` : `REFUSE: ${m.why}`);
}

async function checkRequestCmd() {
  const file = argv[1];
  if (!file) throw new Error("usage: check-request <file>");
  const ch = parse402(readFileSync(file, "utf8"));
  if (!ch) return log("no ECONFRI 402 in that text");
  const m = match(ch);
  if (!m.ok) return log(`REFUSE: ${m.why}`);
  const { req } = await quote(ch.pay);
  const { policy } = await policyFor(m.q.rcpt.split("@")[1].toLowerCase());
  if (policy?.testing && !TESTNETS.has(req.network)) return log(`FAIL t=y but ${req.network} isn't a test network: a payer must refuse`);
  const r = await checkRequest(req, ch, m.q.rcpt);
  if (!r.signed) return log(`${m.q.rcpt.split("@")[1]} doesn't sign its payment requests; nothing more to check`);
  if (!r.failures.length) return log(`PASS: signed payment request for ${m.q.messageId}, ${Number(req.amount) / 1e6} USD to ${req.payTo}`);
  for (const f of r.failures) log(`FAIL ${f}`);
  log(r.testing ? "the domain is testing (t=y): a payer would report this, not refuse" : "a payer must refuse this request");
}

async function payUnsigned() {
  const url = argv[1];
  if (!url) throw new Error("usage: pay-unsigned <pay-url>");
  const p = await pay(url, false);
  log(`unsigned payment: HTTP ${p.status}`, JSON.stringify(p.body));
}

try {
  if (cmd === "send") await send();
  else if (cmd === "check-bounce") await checkBounce();
  else if (cmd === "check-request") await checkRequestCmd();
  else if (cmd === "pay-unsigned") await payUnsigned();
  else console.log("usage: bun agent.ts send --to <addr> [--subject s] [--yes] [--resend] [--unsigned] | check-bounce <file> | check-request <file> | pay-unsigned <pay-url>");
} catch (e) {
  console.error(e instanceof Error ? e.message : e);
  process.exit(1);
}
