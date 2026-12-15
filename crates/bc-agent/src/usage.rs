//! Narrow ACP to displayable measurements before crossing the driver boundary.
use agent_client_protocol::{
    Agent,
    v1::{
        ConnectionTo,
        schema::{Cost as AcpCost, QuotaPool, QuotaStatusRequest, Usage, UsageUpdate as AcpUpdate},
    },
};
use bc_engine::{
    Event,
    usage::{ContextWindow, Cost, QuotaSource, QuotaWindow, RunUsage, Tokens, UsageUpdate},
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::{sync::mpsc, time::timeout};

fn cost(cost: AcpCost) -> Option<Cost> {
    let micros = (cost.amount * 1_000_000.).round();
    let unit = cost.currency;
    if !(0.0..i64::MAX as f64).contains(&micros)
        || !(unit == "credits" || (unit.len() == 3 && unit.bytes().all(|c| c.is_ascii_uppercase())))
    {
        return None;
    }
    Some(Cost {
        micros: micros as i64,
        currency: unit,
    })
}

pub fn context(update: AcpUpdate) -> UsageUpdate {
    UsageUpdate {
        context: (update.size > 0
            && update.size <= i64::MAX as u64
            && update.used <= i64::MAX as u64)
            .then_some(ContextWindow {
                used: update.used as i64,
                size: update.size as i64,
            }),
        session_cost: update.cost.and_then(cost),
        ..Default::default()
    }
}

pub fn tokens(usage: Usage) -> Option<UsageUpdate> {
    // Adapters report zeros for a stopped turn: the usage is unknown, not zero.
    if usage.total_tokens == 0 {
        return None;
    }
    let tokens = Tokens {
        total: usage.total_tokens.try_into().ok()?,
        input: usage.input_tokens.try_into().ok()?,
        output: usage.output_tokens.try_into().ok()?,
        cache_read: usage.cached_read_tokens.and_then(|n| n.try_into().ok()),
        cache_write: usage.cached_write_tokens.and_then(|n| n.try_into().ok()),
        thought: usage.thought_tokens.and_then(|n| n.try_into().ok()),
    };
    Some(UsageUpdate {
        run: RunUsage {
            tokens: Some(tokens),
            cost: None,
        },
        ..Default::default()
    })
}

// Only keep durations and timestamps, never arbitrary meter or pool text.
fn duration(value: &str) -> bool {
    let Some(rest) = value.strip_prefix('P') else {
        return false;
    };
    let (digits, suffix) = match rest.strip_prefix('T') {
        Some(time) => (time, "HMS"),
        None => (rest, "DWMY"),
    };
    let number = digits.trim_end_matches(|c| suffix.contains(c));
    digits.len() == number.len() + 1
        && number.bytes().all(|c| c.is_ascii_digit())
        && number.parse::<u32>().is_ok_and(|n| n > 0)
}

fn timestamp(value: &str) -> bool {
    let Some((date, rest)) = value.split_at_checked(19) else {
        return false;
    };
    fn matches_format(value: &str, format: &str) -> bool {
        value.len() == format.len()
            && value.bytes().zip(format.bytes()).all(|(c, f)| {
                if f == b'#' {
                    c.is_ascii_digit()
                } else {
                    c == f
                }
            })
    }
    if !matches_format(date, "####-##-##T##:##:##") {
        return false;
    }
    let zone = if let Some(frac) = rest.strip_prefix('.') {
        if !frac.starts_with(|c: char| c.is_ascii_digit()) || frac.len() > 15 {
            return false;
        }
        frac.trim_start_matches(|c: char| c.is_ascii_digit())
    } else {
        rest
    };
    zone == "Z" || matches_format(zone, "+##:##") || matches_format(zone, "-##:##")
}

fn windows(pools: Vec<QuotaPool>) -> Vec<QuotaWindow> {
    pools
        .into_iter()
        .flat_map(|pool| pool.meters)
        .filter_map(|meter| {
            let percent = meter.used_percent.or_else(|| {
                let limit = meter.limit?;
                (limit > 0.).then_some(100. * meter.used? / limit)
            })?;
            (percent.is_finite() && percent >= 0.).then(|| QuotaWindow {
                basis_points: (percent * 100.).round() as u32,
                window: meter.window.filter(|s| duration(s)),
                resets_at: meter.resets_at.filter(|s| timestamp(s)),
            })
        })
        .collect()
}

/// Responses racing a newer refresh or a pushed snapshot are obsolete.
#[derive(Clone)]
pub struct Quota {
    events: mpsc::Sender<Event>,
    revision: Arc<AtomicU64>,
}

impl Quota {
    pub fn new(events: mpsc::Sender<Event>) -> Self {
        Self {
            events,
            revision: Arc::default(),
        }
    }

    pub async fn pushed(&self, pools: Vec<QuotaPool>) {
        self.revision.fetch_add(1, Ordering::Relaxed);
        let _ = self
            .events
            .send(Event::Quota(QuotaSource::Update, windows(pools)))
            .await;
    }

    pub fn refresh(&self, cx: &ConnectionTo<Agent>) {
        let revision = self.revision.clone();
        let ticket = revision.fetch_add(1, Ordering::Relaxed) + 1;
        let events = self.events.clone();
        let request = cx.send_request(QuotaStatusRequest::new()).block_task();
        // Keep the connection's main task free to send prompts and cancellation.
        let _ = cx.spawn(async move {
            if let Ok(Ok(reply)) = timeout(Duration::from_secs(8), request).await
                && revision.load(Ordering::Relaxed) == ticket
            {
                let _ = events
                    .send(Event::Quota(QuotaSource::Status, windows(reply.pools)))
                    .await;
            }
            Ok(())
        });
    }
}

#[test]
fn a_stopped_turn_without_usage_is_not_shown_as_zero() {
    assert!(tokens(Usage::new(0, 0, 0)).is_none());
    assert_eq!(
        tokens(Usage::new(5, 3, 2))
            .unwrap()
            .run
            .tokens
            .unwrap()
            .total,
        5
    );
}
