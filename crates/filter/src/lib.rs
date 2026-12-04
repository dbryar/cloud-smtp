//! Email Worker for the edge-mail gateway.
//!
//! Phase 0 scaffold: no pipeline yet. Until phase 3 (shadow mode) every message is rejected
//! with an explicit reason, so an accidental route to this Worker fails loudly instead of
//! silently dropping mail. Pipeline design: `docs/design/concepts/filter-pipeline/README.md`.

use worker::{
    Context, Env, ForwardableEmailMessage, Result, ScheduleContext, ScheduledEvent, event,
};

const NOT_ENABLED: &str = "5.3.2 edge-mail filter is not enabled yet";

#[event(email)]
async fn email(message: ForwardableEmailMessage, _env: Env, _ctx: Context) -> Result<()> {
    worker::console_log!(
        "filter scaffold: rejecting {} -> {} ({} bytes)",
        message.from(),
        message.to(),
        message.raw_size()
    );
    message.set_reject(NOT_ENABLED);
    Ok(())
}

/// Cron: weekly score compaction, and expiry of held mail and tokens (phase 3+).
#[event(scheduled)]
async fn scheduled(event: ScheduledEvent, _env: Env, _ctx: ScheduleContext) {
    worker::console_log!("filter scaffold: cron {} not implemented", event.cron());
}
