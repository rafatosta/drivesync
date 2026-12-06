//! Account-scoped cloud synchronization, including observation, analysis, execution and persistence.
//! Applications consume public account and synchronization contracts without accessing private workers.
//!
//! # Reconciliation and concurrency: algorithm index
//!
//! The Engine separates observation, pure decisions, admission, effects and durable
//! confirmation. The following paths are relative to `engine/src`; implementation
//! modules remain private and are visible in Rustdoc with `--document-private-items`.
//!
//! | Technique | Implementation | Validation |
//! | --- | --- | --- |
//! | Three-way B/L/R reconciliation (Pierce and Vouillon) | `orchestrator/analyzer/models.rs` | `orchestrator/analyzer/tests.rs`: 729 value combinations |
//! | Iterative memoized DFS and tree invariants (Kleppmann et al.) | `detectors/context/capture.rs` | `detectors/context/capture_tests.rs`, Harness tree scenarios |
//! | Source-local logical revisions (Lamport) | `orchestrator/observations.rs` | `orchestrator/tests.rs`, Harness known issues |
//! | Kahn topological ordering | `orchestrator/scheduler.rs` | Scheduler unit tests: 512 directed graphs |
//! | Hierarchical atomic resource reservation (Gray et al.) | `orchestrator/scheduler.rs` | Scheduler unit tests, Harness concurrency |
//! | Bounded producer/consumer admission and compatible-work scheduling | `orchestrator/mod.rs` | `connection/harness/scenarios/concurrency.rs`: limits 1, 2, 4 |
//! | Optimistic validation (Kung and Robinson) and durable checkpoints | `orchestrator/operations/journal.rs`, `inventory/database/write.rs` | Inventory and Operations tests |
//! | Recovery of uncertain effects and conditional HTTP writes | `orchestrator/operations/recovery.rs`, `providers/google/execution/recovery.rs` | `connection/harness/scenarios/recovery.rs`, F5 |
//! | Invalidation of disposable pending work | `orchestrator/pending.rs`, `orchestrator/observations.rs` | Harness known issues, F4 |
//!
//! Admission is currently per session: each Engine instance owns at most one active
//! session per account. There is no global effect limit or account-count cap.
//! A proposed future policy (not implemented) is four effects per session and eight
//! per Engine, with bounded admission requests and round-robin opportunities between
//! eligible accounts. It requires separate lifecycle, cancellation and revalidation
//! acceptance; finite tests cannot establish universal fairness or optimal limits.
//!
//! The Harness methodology and validation commands are in `docs/ENGINE_TEST_HARNESS.md`
//! at the repository root. Finite tests do not prove universal fairness, provider
//! quota compliance, distributed atomicity or production throughput.

pub mod accounts;
pub mod conflicts;
#[allow(dead_code)] // Some diagnostic and recovery contracts are reserved for later policies.
mod detectors;
mod evidence;
#[allow(dead_code)] // Some recovery and conflict writes are reserved for later lifecycle policies.
mod inventory;
pub mod models;
#[allow(dead_code)] // Some operation and recovery policies are still deliberately unsupported.
mod orchestrator;
pub mod placeholder;
mod projections;
pub mod providers;
pub use models::{AccountId, ProviderId, Timestamp};

mod connection;
pub use accounts::{
    Account, AccountState, AccountsError, ListAccountsRequest, ListAccountsResult,
    RemoveAccountRequest, RemoveAccountResult, UpdateAccountRequest, UpdateAccountResult,
};
pub use connection::*;

mod observability;
use observability::{activity, performance};
mod synchronization;
pub use synchronization::*;
