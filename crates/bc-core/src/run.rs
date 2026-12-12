/// A new execution gets a fresh ID, even when retrying the same prompt.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RunId(pub u128);

/// A conversation. Stable across agent sessions and application restarts.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ThreadId(pub u128);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentOutcome {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunStatus {
    Running,
    Cancelling,
    Finished(AgentOutcome),
    /// The process disappeared before it confirmed the outcome.
    /// The engine must reconcile the previous attempt before sending more work.
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunEvent {
    CancelRequested,
    AgentFinished(AgentOutcome),
    ProcessLost,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Run {
    pub id: RunId,
    pub status: RunStatus,
}

impl Run {
    /// Proposes a new state for the engine to persist before publishing it.
    /// Stale or repeated signals have no effect and produce no new revision.
    #[must_use]
    pub fn transition(self, target: RunId, event: RunEvent) -> Option<Self> {
        if self.id != target {
            return None;
        }

        use RunEvent::{AgentFinished, CancelRequested, ProcessLost};
        use RunStatus::{Cancelling, Finished, Interrupted, Running};

        let status = match (self.status, event) {
            (Finished(_) | Interrupted, _) | (Cancelling, CancelRequested) => return None,
            (Running, CancelRequested) => Cancelling,
            (Running | Cancelling, AgentFinished(outcome)) => Finished(outcome),
            (Running | Cancelling, ProcessLost) => Interrupted,
        };
        Some(Self { status, ..self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: Run = Run {
        id: RunId(1),
        status: RunStatus::Running,
    };

    #[test]
    fn stop_is_a_request_until_confirmed() {
        let pending = RUN.transition(RUN.id, RunEvent::CancelRequested).unwrap();
        assert_eq!(pending.status, RunStatus::Cancelling);
        assert_eq!(pending.transition(RUN.id, RunEvent::CancelRequested), None);
        let done = pending
            .transition(RUN.id, RunEvent::AgentFinished(AgentOutcome::Cancelled))
            .unwrap();
        assert_eq!(done.status, RunStatus::Finished(AgentOutcome::Cancelled));
    }

    #[test]
    fn completion_can_race_with_cancellation() {
        let pending = RUN.transition(RUN.id, RunEvent::CancelRequested).unwrap();
        let done = pending
            .transition(RUN.id, RunEvent::AgentFinished(AgentOutcome::Completed))
            .unwrap();
        assert_eq!(done.status, RunStatus::Finished(AgentOutcome::Completed));
    }

    #[test]
    fn process_loss_leaves_an_unconfirmed_result() {
        for status in [RunStatus::Running, RunStatus::Cancelling] {
            let open = Run { status, ..RUN };
            let lost = open.transition(RUN.id, RunEvent::ProcessLost).unwrap();
            assert_eq!(lost.status, RunStatus::Interrupted);
        }
    }

    #[test]
    fn terminal_results_survive_late_events() {
        for status in [
            RunStatus::Finished(AgentOutcome::Completed),
            RunStatus::Finished(AgentOutcome::Cancelled),
            RunStatus::Finished(AgentOutcome::Failed),
            RunStatus::Interrupted,
        ] {
            let closed = Run { status, ..RUN };
            for event in [
                RunEvent::CancelRequested,
                RunEvent::AgentFinished(AgentOutcome::Failed),
                RunEvent::ProcessLost,
            ] {
                assert_eq!(closed.transition(RUN.id, event), None);
            }
        }
    }

    #[test]
    fn a_stale_result_cannot_close_a_new_run() {
        let old_result = RunEvent::AgentFinished(AgentOutcome::Completed);
        assert_eq!(RUN.transition(RunId(2), old_result), None);
    }
}
