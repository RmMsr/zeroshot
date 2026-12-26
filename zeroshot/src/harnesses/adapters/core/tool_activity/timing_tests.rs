//! Time in which tool calls run, on tokio's paused clock.
use super::*;

struct Timeline(ToolActivity);

impl Timeline {
    fn new() -> Self {
        Self(ToolActivity::default())
    }

    async fn wait(&mut self, milliseconds: u64) -> &mut Self {
        tokio::time::advance(Duration::from_millis(milliseconds)).await;
        self
    }

    fn starts(&mut self, id: &str) -> &mut Self {
        self.0.record(identity(Some(id)), false);
        self
    }

    fn ends(&mut self, id: &str) -> &mut Self {
        self.0.record(identity(Some(id)), true);
        self
    }

    fn milliseconds(&self) -> Option<u128> {
        self.0.time(Instant::now()).map(|time| time.as_millis())
    }
}

fn identity(id: Option<&str>) -> ToolIdentity {
    ToolIdentity {
        name: "Bash".into(),
        id: id.map(str::to_owned),
    }
}

#[tokio::test(start_paused = true)]
async fn calls_one_after_another_add_up_without_the_time_between_them() {
    let mut tools = Timeline::new();
    assert_eq!(tools.wait(100).await.milliseconds(), Some(0));
    tools.starts("a").wait(30).await.ends("a");
    tools.wait(1000).await.starts("b").wait(5).await.ends("b");
    assert_eq!(tools.wait(1000).await.milliseconds(), Some(35));
}

#[tokio::test(start_paused = true)]
async fn parallel_and_nested_calls_count_once() {
    let mut parallel = Timeline::new();
    parallel.starts("a").wait(10).await.starts("b");
    parallel.wait(10).await.ends("a").wait(10).await.ends("b");
    assert_eq!(parallel.wait(50).await.milliseconds(), Some(30));

    let mut nested = Timeline::new();
    nested.starts("agent").wait(10).await.starts("inner");
    nested.wait(10).await.ends("inner").wait(10).await;
    nested.ends("agent");
    assert_eq!(nested.wait(50).await.milliseconds(), Some(30));
}

#[tokio::test(start_paused = true)]
async fn a_call_that_never_ends_counts_until_the_invocation_does() {
    let mut tools = Timeline::new();
    tools.starts("a").wait(20).await.ends("a").wait(20).await;
    tools.starts("b").wait(7).await;
    assert_eq!(tools.milliseconds(), Some(27));
    assert_eq!(tools.wait(3).await.milliseconds(), Some(30));
}

#[tokio::test(start_paused = true)]
async fn repeated_reports_change_nothing() {
    let mut tools = Timeline::new();
    tools.starts("a").wait(10).await.starts("a");
    tools.wait(10).await.ends("a").wait(10).await.ends("a");
    tools.starts("a");
    assert_eq!(tools.wait(10).await.milliseconds(), Some(20));
}

#[tokio::test(start_paused = true)]
async fn one_call_that_cannot_be_timed_leaves_the_whole_time_unknown() {
    let mut without_id = Timeline::new();
    without_id.0.record(identity(None), false);
    assert_eq!(without_id.milliseconds(), None);

    let mut without_start = Timeline::new();
    without_start.starts("a").wait(10).await.ends("a").ends("b");
    assert_eq!(without_start.milliseconds(), None);

    let mut lost = Timeline::new();
    lost.starts("a").wait(10).await.ends("a");
    lost.0.lose_record();
    assert_eq!(lost.milliseconds(), None);
}

#[tokio::test(start_paused = true)]
async fn a_call_derived_from_its_completion_is_unknown_unless_it_was_started() {
    let completion = |tools: &mut Timeline| {
        let call = tools.0.record_call_of_completion(identity(Some("a")));
        tools.0.record(identity(Some("a")), true);
        call.is_some()
    };
    let mut started = Timeline::new();
    started.starts("a").wait(10).await;
    assert!(!completion(&mut started));
    assert_eq!(started.milliseconds(), Some(10));

    let mut unstarted = Timeline::new();
    assert!(completion(&mut unstarted));
    assert_eq!(unstarted.milliseconds(), None);
}

#[tokio::test(start_paused = true)]
async fn an_id_can_be_used_again_and_earlier_time_is_kept() {
    let mut tools = Timeline::new();
    tools.starts("a").wait(10).await.ends("a");
    tools.0.forget_ids();
    tools.starts("a").wait(5).await.ends("a");
    assert_eq!(tools.milliseconds(), Some(15));

    // The same ID for a call that still runs cannot be told apart from it.
    tools.starts("b").wait(5).await;
    tools.0.forget_ids();
    tools.starts("b");
    assert_eq!(tools.milliseconds(), None);
}
