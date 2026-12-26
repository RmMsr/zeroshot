//! Loop repetitions of a finished run, derived from its ledger.
use openengine_cluster_protocol::RunId;
use openengine_cluster_server::admission::VerifiedGraph;

use crate::full_v1_reducer::{FullV1Reducer, ReductionInput};
use crate::native_v2_supervisor::{durable_history, next_execution, next_node_instance_for};
use crate::v2_run_ledger::{RunLedger, StoredRun};

/// Rounds after the first one, over all loops and visits. `None` when the recorded history cannot
/// be read or reduced, which is not the same as a run without repetitions.
pub(crate) async fn loop_retries(ledger: &dyn RunLedger, id: &RunId) -> Option<u64> {
    let stored = ledger.get(id).await.ok().flatten()?;
    // Pure graph work never occupies an async reactor thread.
    tokio::task::spawn_blocking(move || reduce(stored))
        .await
        .ok()
        .flatten()
}

fn reduce(stored: StoredRun) -> Option<u64> {
    let executions = durable_history(&stored.snapshot).ok()?;
    let verified = VerifiedGraph {
        compiled_ir: stored.admitted.graph,
        diagnostics: Vec::new(),
    };
    FullV1Reducer::native_v2(&verified)
        .with_dispatch_limit(0)
        .loop_retries(ReductionInput {
            initial_input: &stored.admitted.initial_input,
            executions: &executions,
            next_node_instance: next_node_instance_for(&stored.snapshot, &executions).ok()?,
            next_execution: next_execution(&executions).ok()?,
        })
        .ok()
}
