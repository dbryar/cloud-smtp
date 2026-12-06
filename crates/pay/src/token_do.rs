//! The `Token` Durable Object: one per token, holding [`State`] so that holding a
//! message, quoting a price, settling and releasing are each one atomic step.
//!
//! Internal API (called by the filter and the pay Worker, JSON bodies):
//! - `POST /hold` [`HoldRequest`] → [`HoldResult`]
//! - `GET /state` → [`State`]
//! - `POST /begin` `{amount}` → `{}`, or 409 with a [`SettleError`]
//! - `POST /end` `{payment}` → the released [`Held`] messages (exactly the set quoted at `/begin`)
//! - `POST /unhold` `{id}` → withdraws a hold whose copy couldn't be stored

use edge_mail_core::token::{HoldRequest, Payment, State};
use serde::Deserialize;
use worker::{DurableObject, Env, Method, Request, Response, Result, durable_object};

const KEY: &str = "state";

fn now_secs() -> u64 {
    worker::Date::now().as_millis() / 1000
}

#[durable_object]
pub struct Token {
    state: worker::State,
}

#[derive(Deserialize)]
struct Begin {
    amount: u64,
}

#[derive(Deserialize)]
struct Unhold {
    id: String,
}

#[derive(Deserialize)]
struct End {
    payment: Option<Payment>,
}

impl Token {
    async fn load(&self) -> Result<State> {
        Ok(self
            .state
            .storage()
            .get::<State>(KEY)
            .await?
            .unwrap_or_default())
    }

    async fn save(&self, s: &State) -> Result<()> {
        self.state.storage().put(KEY, s).await
    }
}

impl DurableObject for Token {
    fn new(state: worker::State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let now = now_secs();
        let path = req.path();
        match (req.method(), path.as_str()) {
            (Method::Get, "/state") => Response::from_json(&self.load().await?),
            (Method::Post, "/hold") => {
                let r: HoldRequest = req.json().await?;
                let mut s = self.load().await?;
                let out = s.hold(r, now);
                self.save(&s).await?;
                let at = i64::try_from(s.cleanup_at(now) * 1000).unwrap_or(i64::MAX);
                self.state.storage().set_alarm(at).await?;
                Response::from_json(&out)
            }
            (Method::Post, "/begin") => {
                let b: Begin = req.json().await?;
                let mut s = self.load().await?;
                match s.begin_settle(b.amount, now) {
                    Ok(()) => {
                        self.save(&s).await?;
                        Response::from_json(&serde_json::json!({}))
                    }
                    Err(e) => Ok(Response::from_json(&e)?.with_status(409)),
                }
            }
            (Method::Post, "/unhold") => {
                let u: Unhold = req.json().await?;
                let mut s = self.load().await?;
                s.unhold(&u.id);
                self.save(&s).await?;
                Response::from_json(&serde_json::json!({}))
            }
            (Method::Post, "/end") => {
                let e: End = req.json().await?;
                let mut s = self.load().await?;
                let released = s.end_settle(e.payment, now);
                self.save(&s).await?;
                Response::from_json(&released)
            }
            _ => Response::error("not found", 404),
        }
    }

    /// A week after the last hold expired: nothing is left to pay for or deduplicate.
    async fn alarm(&self) -> Result<Response> {
        let s = self.load().await?;
        let now = now_secs();
        // A hold made after this alarm was set moved it; anything else is stale.
        let due = s.held.iter().map(|h| h.expires_at + 7 * 86_400).max();
        if let Some(due) = due.filter(|&d| d > now + 60) {
            let at = i64::try_from(due * 1000).unwrap_or(i64::MAX);
            self.state.storage().set_alarm(at).await?;
        } else {
            self.state.storage().delete_all().await?;
        }
        Response::empty()
    }
}
