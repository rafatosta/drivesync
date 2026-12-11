//! Transient, account-scoped scheduling hints. They never authorize an effect.
use crate::models::ItemId;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(crate) struct Demands {
    entries: Mutex<BTreeMap<ItemId, usize>>,
    changed: tokio::sync::Notify,
}
impl Demands {
    pub(crate) fn register(self: &Arc<Self>, item: ItemId) -> Demand {
        *self
            .entries
            .lock()
            .unwrap()
            .entry(item.clone())
            .or_default() += 1;
        self.changed.notify_one();
        Demand {
            demands: self.clone(),
            item,
        }
    }
    pub(super) fn pending(&self) -> bool {
        !self.entries.lock().unwrap().is_empty()
    }
    pub(super) async fn changed(&self) {
        self.changed.notified().await;
    }
    pub(crate) fn contains(&self, item: Option<&ItemId>) -> bool {
        item.is_some_and(|item| self.entries.lock().unwrap().contains_key(item))
    }
}
/// Each admitted caller owns a hint until completion, including errors. Coalesced
/// callers cannot clear one another's hint. Durable work outlives this hint.
pub(crate) struct Demand {
    demands: Arc<Demands>,
    item: ItemId,
}
impl Drop for Demand {
    fn drop(&mut self) {
        let mut entries = self.demands.entries.lock().unwrap();
        if let Some(count) = entries.get_mut(&self.item) {
            *count -= 1;
            if *count == 0 {
                entries.remove(&self.item);
            }
        }
    }
}

/// At most three new demanded plans overtake eligible regular work. Continuing
/// reservations finish first and do not consume the new-plan fairness budget.
#[derive(Default)]
pub(super) struct Fairness {
    burst: usize,
}
impl Fairness {
    pub(super) fn select(
        &mut self,
        eligible: impl Iterator<Item = (usize, bool, bool)>,
    ) -> Option<usize> {
        let mut regular = None;
        let mut demand = None;
        for (index, continuing, requested) in eligible {
            if continuing {
                return Some(index);
            }
            if requested {
                demand.get_or_insert(index);
            } else {
                regular.get_or_insert(index);
            }
        }
        if let Some(index) = demand.filter(|_| self.burst < 3 || regular.is_none()) {
            self.burst = (self.burst + 1).min(3);
            Some(index)
        } else {
            if regular.is_some() {
                self.burst = 0;
            }
            regular
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coalesced_hints_are_scoped_and_retired() {
        let demands = Arc::new(Demands::default());
        let item = ItemId("item".into());
        let first = demands.register(item.clone());
        let second = demands.register(item.clone());
        drop(first);
        assert!(demands.contains(Some(&item)));
        assert!(!Demands::default().contains(Some(&item)));
        drop(second);
        assert!(!demands.contains(Some(&item)));
    }
    #[test]
    fn continuous_demand_leaves_every_fourth_admission_to_regular_work() {
        let mut fairness = Fairness::default();
        for _ in 0..20 {
            for expected in [1, 1, 1, 0] {
                assert_eq!(
                    fairness.select([(0, false, false), (1, false, true)].into_iter()),
                    Some(expected)
                );
            }
        }
        assert_eq!(
            fairness.select([(0, false, true), (1, true, false)].into_iter()),
            Some(1)
        );
    }
}
