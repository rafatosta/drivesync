use super::*;
use crate::AccountId;
use std::{collections::BTreeMap, sync::Arc};

pub(crate) fn inactive(available: bool) -> State {
    State {
        functional: if available {
            Functional::NotEstablished
        } else {
            Functional::Unavailable
        },
        lifecycle: Lifecycle::NotStarted,
        operational: Operational::Idle,
        convergence: if available {
            Convergence::Unverified
        } else {
            Convergence::CannotConfirm
        },
        available,
        attention: Attention {
            intervention: !available,
            ..Default::default()
        },
        summary: if available {
            Summary::NotStarted
        } else {
            Summary::Unavailable
        },
    }
}

pub(crate) fn compose(
    revision: u64,
    accounts: BTreeMap<AccountId, Arc<AccountView>>,
    previous: Option<ActivityKey>,
) -> EngineView {
    let mut active_accounts = 0;
    let mut working_accounts = 0;
    let mut waiting_accounts = 0;
    let mut attention_accounts = 0;
    let mut confirmed = 0;
    let mut closed = 0;
    let mut starting = 0;
    let mut stopping = 0;
    let mut available_accounts = 0;
    let mut actions = Vec::new();
    let mut attention = Attention::default();
    let mut convergence = Convergence::Unverified;
    let mut progress = Coverage::Unavailable;
    for account in accounts.values() {
        let s = &account.state;
        available_accounts += usize::from(s.available);
        if s.attention.has_problem() || !s.available {
            attention_accounts += 1;
        }
        attention.conflicts += s.attention.conflicts;
        attention.failures += s.attention.failures;
        attention.pending += s.attention.pending;
        attention.unconfirmed_effects |= s.attention.unconfirmed_effects;
        attention.intervention |= s.attention.intervention;
        match s.lifecycle {
            Lifecycle::NotStarted => continue,
            Lifecycle::Closed => {
                closed += 1;
                continue;
            }
            Lifecycle::Stopping => stopping += 1,
            Lifecycle::Starting => starting += 1,
            Lifecycle::Active => {}
        }
        active_accounts += 1;
        working_accounts += usize::from(s.operational == Operational::Working);
        waiting_accounts += usize::from(s.operational == Operational::Waiting);
        confirmed += usize::from(
            s.convergence == Convergence::Confirmed
                && s.lifecycle == Lifecycle::Active
                && s.available,
        );
        if urgency(s.convergence) > urgency(convergence) {
            convergence = s.convergence;
        }
        actions.extend_from_slice(account.actions());
        if account
            .progress()
            .is_some_and(|p| p.coverage == Coverage::Partial)
        {
            progress = Coverage::Partial;
        } else if progress == Coverage::Unavailable {
            progress = Coverage::Indeterminate;
        }
    }
    let lifecycle = if active_accounts == 0 {
        if closed > 0 {
            Lifecycle::Closed
        } else {
            Lifecycle::NotStarted
        }
    } else if stopping == active_accounts {
        Lifecycle::Stopping
    } else if starting == active_accounts {
        Lifecycle::Starting
    } else {
        Lifecycle::Active
    };
    let operational = if working_accounts > 0 {
        Operational::Working
    } else if waiting_accounts > 0 {
        Operational::Waiting
    } else {
        Operational::Idle
    };
    if confirmed > 0 && confirmed == active_accounts && available_accounts == accounts.len() {
        convergence = Convergence::Confirmed;
    } else if available_accounts < accounts.len() {
        convergence = Convergence::CannotConfirm;
    }
    let mut state = State {
        functional: Functional::NotEstablished,
        lifecycle,
        operational,
        convergence,
        available: accounts.is_empty() || available_accounts > 0,
        attention,
        summary: Summary::Unverified,
    };
    super::projection::classify(&mut state, &actions);
    let featured = super::projection::featured(&actions, previous);
    EngineView {
        revision,
        state,
        accounts,
        active_accounts,
        working_accounts,
        waiting_accounts,
        attention_accounts,
        actions,
        featured,
        progress,
    }
}
fn urgency(c: Convergence) -> u8 {
    match c {
        Convergence::Confirmed | Convergence::Unverified => 0,
        Convergence::Stale => 1,
        Convergence::Checking => 2,
        Convergence::Pending => 3,
        Convergence::CannotConfirm => 4,
    }
}
