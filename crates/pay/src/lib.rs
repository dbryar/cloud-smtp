//! Payment Worker for the edge-mail gateway: answers HTTP 402 and settles payments.
//!
//! Phase 0 scaffold: routes and the `Token` Durable Object exist but return 501.
//! Design: `docs/design/concepts/pay-worker/README.md` (first rail: x402, USDC on Base).

use worker::{
    Context, DurableObject, Env, Request, Response, Result, RouteContext, Router, State,
    durable_object, event,
};

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    Router::new()
        .get_async("/t/:token", not_implemented)
        .post_async("/t/:token/pay", not_implemented)
        .run(req, env)
        .await
}

async fn not_implemented(_req: Request, _ctx: RouteContext<()>) -> Result<Response> {
    Response::error("payment gate not implemented yet", 501)
}

/// One instance per token hash. Holds pending → paid → consumed (or expired) and the held
/// message key, so paying and consuming a token is a single atomic step.
#[durable_object]
pub struct Token {
    #[allow(dead_code)]
    state: State,
}

impl DurableObject for Token {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, _req: Request) -> Result<Response> {
        Response::error("token state not implemented yet", 501)
    }
}
