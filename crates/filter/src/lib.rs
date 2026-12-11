//! Email Worker for the edge-mail gateway.
//!
//! Each zone's Email Routing catch-all sends mail here. The pipeline looks the recipient
//! up, greylists unknown senders, scores the sender, and then delivers, challenges with a
//! 402, defers or rejects. A domain in shadow mode is always delivered, with the verdict
//! it would have got in `X-Edge-Mail-*` headers. Outcomes go to `FEEDBACK_QUEUE`, which
//! this Worker also consumes to update reputation.
//! Design: `docs/design/concepts/filter-pipeline/README.md`.

mod challenge;
mod deliver;
mod pipeline;
mod spamhaus;
mod store;

use edge_mail_core::feedback::Event;
use worker::{
    Context, Date, Env, ForwardableEmailMessage, MessageBatch, MessageExt, Result, ScheduleContext,
    ScheduledEvent, event,
};

#[event(email)]
async fn email(message: ForwardableEmailMessage, env: Env, _ctx: Context) -> Result<()> {
    // An error here reaches the sender as `421 4.3.0` and they retry: that is how
    // greylisting, rate limits and transient failures are signalled.
    pipeline::handle(&message, &env).await
}

/// Applies feedback events to reputation. Configured with `max_concurrency = 1` and a
/// dead-letter queue. Each message is decoded on its own, so one that doesn't decode can't
/// stop the batch: it is retried into the dead-letter queue for someone to look at.
#[event(queue)]
async fn queue(batch: MessageBatch<serde_json::Value>, env: Env, _ctx: Context) -> Result<()> {
    let cfg = pipeline::load_config(&env).await;
    for m in batch.messages()? {
        let ev: Event = match serde_json::from_value(m.body().clone()) {
            Ok(ev) => ev,
            Err(e) => {
                worker::console_error!("feedback message {} doesn't decode: {e}", m.id());
                m.retry();
                continue;
            }
        };
        match store::apply_feedback(&env, &ev, &cfg.dynamics).await {
            Ok(()) => m.ack(),
            Err(e) => {
                worker::console_error!("feedback {} failed, retrying: {e}", ev.message_id);
                m.retry();
            }
        }
    }
    Ok(())
}

/// Every 15 minutes: delete held copies past their TTL. Weekly: nothing yet (score decay
/// is applied on read, so there is no compaction to do).
#[event(scheduled)]
async fn scheduled(event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    let now = Date::now().as_millis() / 1000;
    match event.cron().as_str() {
        "*/15 * * * *" => match challenge::expire_held(&env, now).await {
            Ok(n) => worker::console_log!("cron: expired {n} held message(s)"),
            Err(e) => worker::console_error!("cron: held expiry failed: {e}"),
        },
        other => worker::console_log!("cron {other}: nothing to do"),
    }
}
