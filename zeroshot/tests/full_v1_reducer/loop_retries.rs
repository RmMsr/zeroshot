use super::*;

fn state() -> Value {
    json!({"kind":"record","fields":{
        "items":{"type":{"kind":"array","items":{"kind":"null"}},"required":true}
    }})
}

fn check(name: &str) -> String {
    format!("{name}_check")
}

fn repeat(name: &str, body: Value) -> Value {
    json!({"kind":"loop","name":name,"state":state(),"promotedStatePaths":[],
    "maxIterations":5,"body":body,"until":{
        "kind":"in","value":{"name":check(name),"source":"signal","field":"verdict"},
        "labels":["accepted"]
    }})
}

fn group(name: &str, children: Vec<Value>) -> Value {
    json!({"kind":"seq","name":name,"state":state(),"children":children,"promotedStatePaths":[]})
}

async fn graph(node: Value) -> VerifiedGraph {
    let root = group("run", vec![node, succeed("done")]);
    reducer_test_support::verified_graph(root, state(), true).await
}

/// One settled execution per entry, in order. Visits of one occurrence share its instance.
fn history(entries: &[(&str, &[u64], &str)]) -> Vec<DurableExecution> {
    let mut instances = std::collections::BTreeMap::new();
    (1..)
        .zip(entries)
        .map(|(id, (name, indices, label))| {
            let instance = *instances.entry((*name, *indices)).or_insert(id);
            settled(
                SettledSpec::new(id, instance, name)
                    .map_indices(indices.to_vec())
                    .position(id * 2),
                verdict(label),
            )
        })
        .collect()
}

fn retries(graph: &VerifiedGraph, history: &[DurableExecution]) -> u64 {
    loops(graph, history)
        .values()
        .map(|rounds| rounds.repeated())
        .sum()
}

/// Asserts the visits and rounds of each entered loop, in name order.
fn assert_loops(
    graph: &VerifiedGraph,
    history: &[DurableExecution],
    expected: &[(&str, u64, u64)],
) {
    let loops = loops(graph, history);
    let actual: Vec<_> = loops
        .iter()
        .map(|(name, rounds)| (name.as_str(), rounds.visits, rounds.rounds))
        .collect();
    assert_eq!(actual, expected);
}

fn loops(
    graph: &VerifiedGraph,
    history: &[DurableExecution],
) -> std::collections::BTreeMap<openengine_cluster_protocol::NodeName, LoopRounds> {
    let initial = json!({"items":[null,null]});
    let input = ReductionInput {
        initial_input: &initial,
        executions: history,
        next_execution: history.len() as u64 + 1,
        next_node_instance: history.len() as u64 + 1,
    };
    let reducer = FullV1Reducer::native_v2(graph).with_dispatch_limit(0);
    let traced = reducer.reduce_with_trace(input.clone()).assert_value();
    assert_eq!(
        reducer.reduce(input.clone()).assert_value(),
        traced.reduction
    );
    reducer.loop_retries(input).assert_value()
}

#[tokio::test]
async fn a_graph_without_loops_has_no_retries() {
    let graph = graph(verifier("only_check", 1)).await;
    assert_eq!(
        retries(&graph, &history(&[("only_check", &[], "rejected")])),
        0
    );
    assert_loops(&graph, &history(&[("only_check", &[], "rejected")]), &[]);
}

#[tokio::test]
async fn every_round_after_the_first_is_a_retry() {
    let graph = graph(repeat("fix", verifier("fix_check", 1))).await;
    let rounds: [(&str, &[u64], &str); 3] = [
        ("fix_check", &[], "rejected"),
        ("fix_check", &[], "rejected"),
        ("fix_check", &[], "accepted"),
    ];
    assert_eq!(retries(&graph, &history(&rounds[2..])), 0);
    assert_eq!(retries(&graph, &history(&rounds[1..])), 1);
    assert_eq!(retries(&graph, &history(&rounds)), 2);
    assert_loops(&graph, &history(&rounds), &[("fix", 1, 3)]);
    assert_loops(&graph, &[], &[]);
}

#[tokio::test]
async fn a_stopped_round_counts_but_the_one_after_it_never_started() {
    let graph = graph(repeat("fix", verifier("fix_check", 1))).await;
    let rounds: [(&str, &[u64], &str); 2] = [
        ("fix_check", &[], "rejected"),
        ("fix_check", &[], "rejected"),
    ];
    // Stopping a run settles its active executions as failed, which does not end this loop.
    let mut settled = history(&rounds);
    let stopped = settled.last_mut().assert_value();
    stopped.state = DurableExecutionState::Settled {
        position: HistoryPosition::new(4).assert_value(),
        outcome: WorkerOutcome::declared_failure(
            openengine_cluster_protocol::WorkerErrorCode::Crash,
        ),
    };
    assert_eq!(retries(&graph, &settled), 1);

    let mut active = history(&rounds);
    active.last_mut().assert_value().state = DurableExecutionState::Active;
    assert_eq!(retries(&graph, &active), 1);
    assert_eq!(retries(&graph, &history(&rounds[..1])), 0);
}

#[tokio::test]
async fn nested_loops_add_up_over_every_visit() {
    let inner = repeat("inner", verifier("inner_check", 1));
    let body = group("body", vec![inner, verifier("outer_check", 1)]);
    let graph = graph(repeat("outer", body)).await;
    // The inner loop takes three rounds in its first visit and two in its second.
    let history = history(&[
        ("inner_check", &[], "rejected"),
        ("inner_check", &[], "rejected"),
        ("inner_check", &[], "accepted"),
        ("outer_check", &[], "rejected"),
        ("inner_check", &[], "rejected"),
        ("inner_check", &[], "accepted"),
        ("outer_check", &[], "accepted"),
    ]);
    assert_eq!(retries(&graph, &history), 2 + 1 + 1);
    // Each outer round visits the inner loop anew.
    assert_loops(&graph, &history, &[("inner", 2, 5), ("outer", 1, 2)]);
}

#[tokio::test]
async fn each_map_item_has_its_own_visit_of_a_loop() {
    let body = repeat("fix", verifier("fix_check", 1));
    let graph = graph(
        json!({"kind":"map","name":"each","state":state(),"body":body,
        "over":{"source":"state","path":["items"]},"maxItems":2,"promotedStatePaths":[]}),
    )
    .await;
    let history = history(&[
        ("fix_check", &[0], "rejected"),
        ("fix_check", &[1], "accepted"),
        ("fix_check", &[0], "rejected"),
        ("fix_check", &[0], "accepted"),
    ]);
    assert_eq!(retries(&graph, &history), 2);
    // Three rounds for the first item and one for the second.
    assert_loops(&graph, &history, &[("fix", 2, 4)]);
}

/// An embedded profile that ends with `terminal` once its `body` is done.
fn embedded(body: Value, terminal: Value) -> Value {
    json!({"kind":"profile","name":"call","profile":"called","initialInput":state(),
        "body":group("called_root", vec![body, terminal])})
}

/// `loop(seq[profile(work), fix_check])`, where rejected work fails the profile.
async fn loop_around_a_profile() -> VerifiedGraph {
    let accepted = json!({
        "kind":"in","value":{"name":"work","source":"signal","field":"verdict"},
        "labels":["accepted"]
    });
    let terminal = json!({"kind":"choice","name":"work_result","state":state(),
        "promotedStatePaths":[],"branches":[{"when":accepted,"node":succeed("work_done")}],
        "otherwise":{"kind":"fail","name":"work_failed","reason":"blocked"}});
    let profile = embedded(verifier("work", 1), terminal);
    let body = group("body", vec![profile, verifier("fix_check", 1)]);
    graph(repeat("fix", body)).await
}

#[tokio::test]
async fn a_round_counts_as_soon_as_an_embedded_profile_works_in_it() {
    let graph = loop_around_a_profile().await;
    let history = |work: &str| {
        history(&[
            ("work", &[], "accepted"),
            ("fix_check", &[], "rejected"),
            ("work", &[], work),
        ])
    };
    let mut active = history("accepted");
    active.last_mut().assert_value().state = DurableExecutionState::Active;
    assert_eq!(retries(&graph, &active), 1);
    assert_eq!(retries(&graph, &history("rejected")), 1);
    assert_eq!(retries(&graph, &history("accepted")), 1);
    assert_eq!(retries(&graph, &active[..2]), 0);
    assert_eq!(retries(&graph, &active[..1]), 0);
}

#[tokio::test]
async fn loops_around_and_inside_a_profile_are_counted_once() {
    let inner = repeat("inner", verifier("inner_check", 1));
    let profile = embedded(inner, succeed("called_done"));
    let body = group("body", vec![profile, verifier("outer_check", 1)]);
    let graph = graph(repeat("outer", body)).await;
    let history = history(&[
        ("inner_check", &[], "rejected"),
        ("inner_check", &[], "rejected"),
        ("inner_check", &[], "accepted"),
        ("outer_check", &[], "rejected"),
        ("inner_check", &[], "rejected"),
        ("inner_check", &[], "accepted"),
        ("outer_check", &[], "accepted"),
    ]);
    for (length, expected) in [(3, 2), (4, 2), (5, 2 + 1), (6, 2 + 1 + 1), (7, 2 + 1 + 1)] {
        assert_eq!(retries(&graph, &history[..length]), expected, "{length}");
    }
    assert_loops(&graph, &history, &[("inner", 2, 5), ("outer", 1, 2)]);
}
