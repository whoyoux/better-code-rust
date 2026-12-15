//! ACP reports context and money per session, tokens per prompt, and quota per provider.
//! Never keep account labels, identifiers, descriptions, URLs or adapter metadata.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cost {
    /// Millionths of a currency unit. Round before subtracting cumulative amounts.
    pub micros: i64,
    pub currency: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextWindow {
    pub used: i64,
    pub size: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tokens {
    pub total: i64,
    pub input: i64,
    pub output: i64,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    pub thought: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunUsage {
    pub tokens: Option<Tokens>,
    pub cost: Option<Cost>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotaWindow {
    /// Hundredths of a percent. ACP allows overages above 100%.
    pub basis_points: u32,
    /// ISO 8601 duration, if supplied.
    pub window: Option<String>,
    /// RFC 3339, if supplied.
    pub resets_at: Option<String>,
}

pub type Quotas = std::collections::BTreeMap<String, Vec<QuotaWindow>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaSource {
    Status,
    Update,
}

/// The driver supplies context/cumulative spend or the final token counts.
/// The pump fills in the running per-turn amounts before delivery to the UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageUpdate {
    pub context: Option<ContextWindow>,
    pub session_cost: Option<Cost>,
    pub run: RunUsage,
}

/// The initial zero is known only for a newly created session. A missing
/// reading breaks the chain: never charge two turns' spend to the latter.
#[derive(Default)]
pub(crate) struct Meter {
    fresh: bool,
    /// The baseline is our saved reading from an earlier process, and this
    /// agent may have started counting from zero since.
    unsure: bool,
    pub started: bool,
    baseline: Option<Cost>,
    latest: Option<Cost>,
    pub context: Option<ContextWindow>,
    pub run: RunUsage,
}

impl Meter {
    pub fn open(&mut self, resumed: bool, baseline: Option<Cost>, may_restart: bool) {
        self.fresh = !resumed;
        self.unsure = resumed && may_restart;
        self.baseline = baseline;
    }

    pub fn idle(&mut self, thread: bc_core::ThreadId, update: &UsageUpdate) -> crate::Change {
        self.context = update.context.or(self.context);
        if let Some(cost) = &update.session_cost {
            self.open(true, Some(cost.clone()), false);
        }
        crate::Change::SessionUsage {
            thread,
            context: self.context,
            session_cost: self.baseline.clone(),
        }
    }

    pub fn update(&mut self, cost: Cost) {
        if self.unsure
            && let Some(base) = &self.baseline
            && base.currency == cost.currency
            && cost.micros > 0
            && (cost.micros < base.micros || base.micros == 0)
        {
            // A counter that only grows is below its old value: it restarted
            // with this process and holds nothing but this turn.
            self.fresh = true;
            self.unsure = false;
        }
        self.run.cost = if self.fresh {
            Some(cost.clone())
        } else if self.unsure {
            // Either this turn alone or the earlier ones too. Do not guess.
            None
        } else {
            self.baseline.as_ref().and_then(|base| {
                (base.currency == cost.currency && cost.micros >= base.micros).then_some(())?;
                Some(Cost {
                    micros: cost.micros.checked_sub(base.micros)?,
                    currency: cost.currency.clone(),
                })
            })
        };
        self.latest = Some(cost);
    }

    pub fn finish(&mut self) -> Option<Cost> {
        self.fresh = false;
        self.unsure = false;
        self.started = false;
        self.run = RunUsage::default();
        self.baseline = self.latest.take();
        self.baseline.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_differences_in_a_known_currency_and_session_are_costs() {
        let usd = |micros| Cost {
            micros,
            currency: "USD".into(),
        };
        let mut meter = Meter::default();
        meter.open(true, Some(usd(12)), false);
        meter.update(usd(15));
        meter.update(usd(20));
        assert_eq!(meter.run.cost, Some(usd(8)));
        meter.finish();
        meter.update(usd(20));
        assert_eq!(meter.run.cost, Some(usd(0)));
        meter.finish();
        meter.update(usd(10));
        assert_eq!(meter.run.cost, None);
        meter.finish();
        meter.update(Cost {
            micros: 30,
            currency: "EUR".into(),
        });
        assert_eq!(meter.run.cost, None);
        meter.finish();
        meter.finish();
        meter.update(usd(100));
        assert_eq!(meter.run.cost, None);
    }

    #[test]
    fn a_counter_that_may_restart_on_resume_never_yields_a_wrong_cost() {
        let usd = |micros| Cost {
            micros,
            currency: "USD".into(),
        };
        let resumed = |base| {
            let mut meter = Meter::default();
            meter.open(true, base, true);
            meter
        };
        // The readings of USG-05b: 8764 before, 5179 after the resume.
        let mut meter = resumed(Some(usd(8764)));
        meter.update(usd(5179));
        assert_eq!(meter.run.cost, Some(usd(5179)));
        // Still the same turn and the same counter.
        meter.update(usd(9000));
        assert_eq!(meter.run.cost, Some(usd(9000)));
        meter.finish();
        meter.update(usd(9500));
        assert_eq!(meter.run.cost, Some(usd(500)));

        // 10000 for this turn, or 1236 after 8764? The next turn is certain.
        let mut meter = resumed(Some(usd(8764)));
        meter.update(usd(10_000));
        assert_eq!(meter.run.cost, None);
        meter.finish();
        meter.update(usd(10_300));
        assert_eq!(meter.run.cost, Some(usd(300)));

        // Crashed runs can report zero. No baseline proves nothing either.
        let mut meter = resumed(Some(usd(8764)));
        meter.update(usd(0));
        assert_eq!(meter.run.cost, None);
        let mut meter = resumed(None);
        meter.update(usd(5));
        assert_eq!(meter.run.cost, None);

        // The agent's own reading before the turn settles it.
        let mut meter = resumed(Some(usd(8764)));
        let idle = UsageUpdate {
            session_cost: Some(usd(8764)),
            ..Default::default()
        };
        meter.idle(crate::EngineHandle::new_thread_id(), &idle);
        meter.update(usd(10_000));
        assert_eq!(meter.run.cost, Some(usd(1236)));
    }
}
