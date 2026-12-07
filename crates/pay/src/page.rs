//! The direct-payment page (draft 6.2.2): what a person sees after following the link in
//! a bounce. It shows enough for the sender to recognize their own message and pays
//! from the person's own wallet by x402. It has no card or bank fields, ever.

use edge_mail_core::token::ChallengeReason;
use edge_mail_core::x402::Requirements;

pub struct View<'a> {
    pub mail_from: &'a str,
    pub rcpt_to: &'a str,
    pub count: usize,
    pub first_received: u64,
    pub expires: u64,
    pub price: &'a str,
    pub network_label: &'a str,
    pub requirements: &'a Requirements,
    pub reason: ChallengeReason,
    /// The signed payment request (JWS), when the receiver signs.
    pub signed_request: Option<&'a str>,
}

/// Why the payment is asked for, worded from the hold's reason. Unknown senders aren't
/// challenged (they start at the gate threshold), so this never says "doesn't know you".
fn why(reason: ChallengeReason, rcpt: &str) -> String {
    let rest = "Once paid, it's delivered straight away; you don't need to send it again.";
    match reason {
        ChallengeReason::Reputation => format!(
            "<strong>{rcpt}</strong>'s mail server asks a payment before it delivers mail from you, \
             because of how mail from you has been received before. The price reflects that history. {rest}"
        ),
        ChallengeReason::FirstContactVolume => format!(
            "<strong>{rcpt}</strong>'s domain hasn't had mail from you before, and you've written to \
             several of its addresses, so its mail server asks a small payment for this one, like postage. {rest}"
        ),
    }
}

/// The signed request, for a wallet or mail service to check against the recipient
/// domain's DNS. The page can't vouch for itself, so it only shows where to check.
fn signed(v: &View) -> String {
    let Some(jws) = v.signed_request else {
        return String::new();
    };
    let domain = esc(v.rcpt_to.rsplit_once('@').map_or("", |(_, d)| d));
    let jws = esc(jws);
    format!(
        "<details class=\"note\"><summary>Signed payment request</summary>\
         <p>{domain} signed this request. A wallet or mail service that supports ECONFRI checks it \
         against <code>_econfri-pay.{domain}</code> in DNS and the <code>c=</code> code in your bounce \
         before it pays. This page can't check itself for you.</p>\
         <pre style=\"white-space:pre-wrap;overflow-wrap:anywhere;font-size:.75rem\">{jws}</pre></details>"
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn iso(secs: u64) -> String {
    let ms = worker::wasm_bindgen::JsValue::from_f64((secs * 1000) as f64);
    String::from(worker::js_sys::Date::new(&ms).to_iso_string())
}

const STYLE: &str = r#"
:root{--bg:#f7f7f5;--card:#fff;--fg:#1d1d1b;--muted:#5f5f5a;--line:#e2e2dc;--accent:#1f5fbf;--accent-fg:#fff;--ok:#1d7a3a;--warn:#8a5a00;--err:#a52a2a}
@media (prefers-color-scheme:dark){:root{--bg:#141413;--card:#1e1e1c;--fg:#ececea;--muted:#a3a39c;--line:#33332f;--accent:#6ea2ff;--accent-fg:#0b1a33;--ok:#5cc97c;--warn:#e0b050;--err:#ff8a80}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}
main{max-width:34rem;margin:0 auto;padding:2rem 1rem}
.card{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:1.5rem}
h1{font-size:1.3rem;margin:0 0 .5rem}
p{margin:.5rem 0}
dl{display:grid;grid-template-columns:auto 1fr;gap:.35rem 1rem;margin:1rem 0}
dt{color:var(--muted)}dd{margin:0;overflow-wrap:anywhere}
.price{font-size:1.6rem;font-weight:600;font-variant-numeric:tabular-nums}
button{font:inherit;font-weight:600;background:var(--accent);color:var(--accent-fg);border:0;border-radius:8px;padding:.75rem 1.25rem;width:100%;cursor:pointer}
button:disabled{opacity:.6;cursor:default}
.note{color:var(--muted);font-size:.9rem}
.safety{border-left:3px solid var(--warn);padding-left:.75rem;margin-top:1.25rem}
#status{min-height:1.5rem;margin-top:.75rem}
.ok{color:var(--ok)}.err{color:var(--err)}
"#;

fn shell(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <title>{}</title><style>{STYLE}</style></head><body><main><div class=\"card\">{body}</div></main></body></html>",
        esc(title)
    )
}

const SAFETY: &str = "<p class=\"note safety\">A genuine ECONFRI payment is only ever made from a crypto wallet. \
This page will never ask for card or bank details, and no ECONFRI payment request ever arrives as an email. \
If either happens, it's fraud.</p>";

/// A plain message page (paid, expired, not found, refused).
pub fn message(title: &str, text: &str) -> String {
    shell(
        title,
        &format!("<h1>{}</h1><p>{}</p>{SAFETY}", esc(title), esc(text)),
    )
}

/// The sender's service has published an ECONFRI key, so only it can pay (draft 6.2.1).
pub fn service_only(v: &View) -> String {
    shell(
        "Payment through your mail service",
        &format!(
            "<h1>Pay through your mail service</h1>\
             <p>Your message to <strong>{}</strong> is held until it's paid for, but the service that sent it \
             handles ECONFRI payments itself. Open your mail app or your provider's website to approve the payment there.</p>\
             <p class=\"note\">This page can't take the payment directly.</p>{SAFETY}",
            esc(v.rcpt_to)
        ),
    )
}

/// The payment page.
pub fn pay(v: &View) -> String {
    let req = serde_json::to_string(v.requirements)
        .unwrap_or_default()
        .replace('<', "\\u003c");
    let what = if v.count == 1 {
        "Your message was held".to_string()
    } else {
        format!("Your {} messages were held", v.count)
    };
    let body = format!(
        r#"<h1>{what} until you pay</h1>
<p>{why}</p>
<dl>
<dt>From</dt><dd>{from}</dd>
<dt>To</dt><dd>{rcpt}</dd>
<dt>Received</dt><dd><time datetime="{recv}">{recv}</time>{more}</dd>
<dt>Pay by</dt><dd><time datetime="{exp}">{exp}</time></dd>
<dt>Price</dt><dd class="price">{price} USDC</dd>
<dt>Network</dt><dd>{network}</dd>
</dl>
<button id="pay" type="button">Pay {price} USDC with your wallet</button>
<p id="status" role="status" aria-live="polite"></p>
<p class="note">Didn't send this? Close this page; nothing happens unless you pay.</p>
{signed}
{SAFETY}
<script type="application/json" id="req">{req}</script>
<script>{SCRIPT}</script>"#,
        why = why(v.reason, &esc(v.rcpt_to)),
        signed = signed(v),
        rcpt = esc(v.rcpt_to),
        from = esc(v.mail_from),
        recv = esc(&iso(v.first_received)),
        more = if v.count > 1 {
            " (first of several)"
        } else {
            ""
        },
        exp = esc(&iso(v.expires)),
        price = esc(v.price),
        network = esc(v.network_label),
    );
    shell("Message held for payment", &body)
}

/// Signs an EIP-3009 TransferWithAuthorization with the browser wallet and sends it as an
/// x402 v2 PAYMENT-SIGNATURE. No libraries: EIP-1193 calls only.
const SCRIPT: &str = r#"
(function(){
  for (const t of document.querySelectorAll('time')) {
    const d = new Date(t.dateTime); if (!isNaN(d)) t.textContent = d.toLocaleString();
  }
  const req = JSON.parse(document.getElementById('req').textContent);
  const btn = document.getElementById('pay'), status = document.getElementById('status');
  const say = (text, cls) => { status.textContent = text; status.className = cls || ''; };
  const chainId = Number(req.network.split(':')[1]);
  btn.addEventListener('click', async () => {
    const eth = window.ethereum;
    if (!eth) { say('No wallet found. Open this link in your wallet app\'s browser (for example MetaMask or Coinbase Wallet).', 'err'); return; }
    btn.disabled = true;
    try {
      say('Connecting to your wallet…');
      const [from] = await eth.request({ method: 'eth_requestAccounts' });
      const hex = '0x' + chainId.toString(16);
      if ((await eth.request({ method: 'eth_chainId' })) !== hex) {
        say('Switching network…');
        await eth.request({ method: 'wallet_switchEthereumChain', params: [{ chainId: hex }] });
      }
      const now = Math.floor(Date.now() / 1000);
      const nonce = '0x' + Array.from(crypto.getRandomValues(new Uint8Array(32)), b => b.toString(16).padStart(2, '0')).join('');
      const authorization = { from, to: req.payTo, value: req.amount,
        validAfter: String(now - 600), validBefore: String(now + req.maxTimeoutSeconds), nonce };
      const typed = {
        types: {
          EIP712Domain: [{name:'name',type:'string'},{name:'version',type:'string'},{name:'chainId',type:'uint256'},{name:'verifyingContract',type:'address'}],
          TransferWithAuthorization: [{name:'from',type:'address'},{name:'to',type:'address'},{name:'value',type:'uint256'},{name:'validAfter',type:'uint256'},{name:'validBefore',type:'uint256'},{name:'nonce',type:'bytes32'}]
        },
        primaryType: 'TransferWithAuthorization',
        domain: { name: req.extra.name, version: req.extra.version, chainId, verifyingContract: req.asset },
        message: authorization
      };
      say('Approve the payment in your wallet…');
      const signature = await eth.request({ method: 'eth_signTypedData_v4', params: [from, JSON.stringify(typed)] });
      const payment = { x402Version: 2, resource: { url: location.href.split('#')[0] }, accepted: req, payload: { signature, authorization } };
      say('Settling…');
      const r = await fetch(location.pathname.replace(/\/$/, '') + '/pay', { method: 'POST', headers: { 'PAYMENT-SIGNATURE': btoa(JSON.stringify(payment)) } });
      const out = await r.json().catch(() => ({}));
      if (r.ok) { say('Paid. Your message is on its way.', 'ok'); btn.textContent = 'Paid'; return; }
      say(out.message || ('Payment failed (' + (out.error || r.status) + '). Nothing was charged.'), 'err');
      if (out.error === 'amount_changed') setTimeout(() => location.reload(), 2500);
    } catch (e) {
      say((e && e.message) || 'Payment cancelled.', 'err');
    }
    btn.disabled = false;
  });
})();
"#;
