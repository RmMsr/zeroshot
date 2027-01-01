---
started_at: 2026-12-31T21:34:26Z
updated_at: 2027-01-01T10:27:21Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/15
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2d0af-c57c-7932-973f-e279934397b6
runner_attempts: 6
runner_seconds: 16006
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 1507, output: 1104675, cache_read: 90278762, cache_creation: 14113136}
  attempts:
    - {seconds: 3920, tokens: {input: 261, output: 269059, cache_read: 24418337, cache_creation: 2382162}}
    - {seconds: 3233, tokens: {input: 472, output: 276491, cache_read: 20297950, cache_creation: 3311625}}
    - {seconds: 2793, after: "review findings: 0 high, 2 medium", tokens: {input: 236, output: 183318, cache_read: 15271488, cache_creation: 2735282}}
    - {seconds: 1290, tokens: {input: 96, output: 55107, cache_read: 2952283, cache_creation: 966443}}
    - {seconds: 3035, after: conflicts with with-intent-factory, tokens: {input: 220, output: 150694, cache_read: 12921221, cache_creation: 2380225}}
    - {seconds: 1735, after: conflicts with with-intent-factory, tokens: {input: 222, output: 170006, cache_read: 14417483, cache_creation: 2337399}}
---
The readable benchmark comparison is a visual card

The human-readable output of `zeroshot bench compare` is a set of dense tables. It is hard to see which measurements changed, how much, and whether the values of both sides overlap. See the Benchmarking criteria of the Solution Intent Record.

    ── status-json ─────────────────────────────────────────────────────────────────────────────────────────────────────────────
    ○ BASELINE  latest baseline, last 7 days · 8 samples, 8 succeeded
      2026-12-24 01:53 UTC  <sample-id>  succeeded
      2026-12-25 01:53 UTC  <sample-id>  succeeded
      2026-12-26 01:53 UTC  <sample-id>  succeeded
      …

    ● COMPARED  experiment "terse prompt" · 5 samples, 5 succeeded
      2026-12-28 21:05 UTC  <sample-id>  succeeded
      2026-12-28 22:05 UTC  <sample-id>  succeeded
      …
    ── Time ────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
                             -4h   -30m   -5m  -1m    0    +1m  +5m  +30m    +4h   Majority range (full range)
    wallTimeMs
      baseline       15m 21s                   ───────○─────           ◦         14m 00s - 16m 00s (14m 00s - 48m 00s)
      compared       10m 30s              ━●          │         •                9m 00s - 11m 00s (9m 00s - 19m 00s)
      delta          -4m 51s               ███████████│                          -31.6%
    ┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
    time.toolMs
      baseline        6m 33s                     ─────○──── ◦                    6m 00s - 6m 54s (6m 00s - 7m 24s)
      compared        6m 30s                      ━━━●━━━ •                      6m 06s - 6m 42s (6m 06s - 7m 00s)
      delta              -3s                         █│                          -0.8%
    ── Tokens and cost ─────────────────────────────────────────────────────────────────────────────────────────────────────────
                             ÷10          ÷3  ÷2    same    ×2  ×3           ×10   Majority range (full range)
    tokenUsage.inputTokens
      baseline       332,500                         ─○ ◦                        310,000 - 340,000 (310,000 - 402,000)
      compared       251,000                      ━●━ │•                         230,000 - 262,000 (230,000 - 350,000)
      delta          -81,500                       ███│                          -24.5%
    ┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
    tokenUsage.outputTokens
      baseline        13,650                         ─○  ◦                       12,000 - 14,200 (12,000 - 17,400)
      compared       221,000                          │                       ▶  205,000 - 235,000 (205,000 - 268,000)
      delta         +207,350                          │███████████████████████▶  +1,519.0%
    ┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
    cost.usd
      baseline         $1.83                                                     $1.74 - $1.88 ($1.74 - $2.20)
      compared       unknown
      delta              n/a
    ── Counts ──────────────────────────────────────────────────────────────────────────────────────────────────────────────────
                                                                                 Majority range (full range)
    loopIterations
      baseline             1                                                     1 - 1
      compared             2                                                     1 - 2 (1 - 4)
      delta               +1                                                     +100.0%
    ── Starting conditions ─────────────────────────────────────────────────────────────────────────────────────────────────────
                                          baseline            compared
    graph                                 3b9d3b9d3b9d        77e077e077e0
    tags.build                            not present         3f9c2ab
    ── Notes ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────
    Differences are the median of the compared side minus the median of the baseline.
    Cannot be confirmed as equal, because a value is unknown: nodes.worker.harnessVersion

The card replaces the current human-readable output. The example shows the layout; `…` and `<sample-id>` only shorten it here.

Layout:

- The header states for each side what was selected: `latest baseline, last N days` against `experiment "NAME"`, or without an experiment `earlier baselines, last N days` against `newest baseline sample`. It also shows the number of samples and outcomes, and lists every sample with its ID and, if it failed, the reason.
- Sections follow in this order: measurements (time, tokens and cost, counts), starting conditions, gradings, notes. A titled line starts each section and a lighter line separates the measurements. There is no frame around the output and no line at its sides.
- Each measurement shows the median of both sides and the delta, absolute and in percent. The column headed `Majority range (full range)` shows the full range only when it differs from the majority range.
- When values are missing, the side states how many are known, e.g. `2 of 3 known`. Incomplete values keep their `*`.
- When the terminal is too narrow, the full range moves to its own line. The graph keeps its width.

Majority range:

- It is the shortest range between two known values that contains at least 75% of the known values, rounded up. Of equally short ranges, the one whose centre is closest to the median counts.
- With 2 or 3 values it is the full range. No value is removed as an outlier, and the median uses all known values.
- JSON contains the majority range for each side of a measurement.

Graph:

- The centre line is the baseline median. The baseline is drawn with `─ ○ ◦`, the compared side with `━ ● •`: a line for the majority range, a large point for the median, and a small point for a minimum or maximum outside the majority range. The delta is a bar from the baseline median to the compared median.
- Both sides stay distinguishable without colour. Colour is used only in a terminal and does not rate a change as good or bad.
- Time has a fixed logarithmic scale of the absolute difference `d`, up to 4 hours in both directions: `sign(d) * ln(1 + |d| / 10 s) / ln(1 + 4 h / 10 s)`.
- Tokens and cost have a fixed logarithmic scale of the ratio to the baseline median, from ÷10 to ×10.
- `◀` and `▶` mark values beyond the scale. Each scale has its axis labels once, at the top of its section.
- Counts, including review findings, have numbers only. The same holds for a measurement that is unknown on one side, and for tokens and cost when the baseline median is 0.

Starting conditions and notes:

- The starting conditions list only known differences. Parts that cannot be confirmed as equal are named in one note instead of a table. JSON still lists them with their values.
- All warnings and notes are in the last section, including the one about few samples.
- A note names a side that has two groups, e.g. `wallTimeMs: baseline has two groups, 2 samples near 3m 56s and 2 near 13m 42s`. It appears when the largest gap between neighbouring values is more than half of the full range and at least 2 values are on each side of it.

The benchmarking guide shows the card and explains the majority range, both scales and the symbols.

Tests cover an outlier on each side, 1 to 4 samples per side, values beyond both ends of a scale, a baseline median of 0, a measurement unknown on one side, two groups, drift without an experiment, a narrow terminal and output without colour.
