# Benchmarking okctx

[한국어](Benchmarks-KO.md)

Measure the cost of getting the right evidence into the agent’s context. Keep retrieval, reading, judgment and answer generation separate so a fast lookup cannot hide a missing source or an extra model call.

[Results and reproduction commands](https://github.com/BAEM1N/okctx/tree/main/bench) · [Source code](https://github.com/BAEM1N/okctx)

## Which comparison answers my question?

| Question | Keep fixed | Change | Record |
|---|---|---|---|
| How does search scale? | Query IDs, machine, result limit, warm index | 1,000 to 1,486,752 Korean MIRACL passages | Hit@1/3, p50/p95 lookup, peak resident memory |
| How much does the agent read? | Same ranked candidates | Full bodies, first body, or titles followed by a selection | All response tokens including follow-ups and missed evidence |
| Does local embedding reuse help? | Model files, CPU threads, questions and document vectors | Fresh query slots, repeated stream, previously occupied slots | First response, re-encodes, output equality and elapsed time |
| Can a link complete the evidence? | Five returned passages per MuSiQue question | Number of starting documents and link targets | Any support, complete support and transmitted tokens |
| Is a judge worthwhile? | Same ranking, budget and generator | Local rule, Jev, minimum potential saving | Judge requests, fallbacks, exact match, total tokens, seconds and USD |

## Does a judgment help the answer?

Run the same generator separately for every condition. Group by source article when estimating uncertainty. Split the questions by whether the **ordered evidence actually changed**.

On 460 KorQuAD questions, Jev changed the input for 31. Auto and Jev each won one of those 31. The remaining 429 had identical inputs, but 27 changed their exact-match outcome. This explains how the totals can differ by five while a change in evidence explains none of that net difference.

If a long first body overflows the budget, follow its ID and count all extra reads before scoring. Measure the search, the answer, and the elapsed time from query to final answer separately. Include stalled calls. Report aborted attempts and billed usage separately.

[Results and uncertainty](https://github.com/BAEM1N/okctx/releases/download/v0.4.0/okctx-benchmarks-20261230.zip) · [Run the three policies](https://github.com/BAEM1N/okctx/blob/main/bench/REPRODUCE.md)

## Does a routing decision help?

Use a fixed hybrid search as well as BM25 and adaptive controls. Keep the evidence reader and answer model identical. Report what the router actually selected after low-confidence fallbacks. Separate a new decision, a cached decision with a fresh query vector, and a repeated vector. Measure the first request of each stream independently.

In the [six-way comparison](https://github.com/BAEM1N/okctx/blob/main/bench/README.md#choosing-a-search-method), live routing changed the ordered input on 30 of 460 questions relative to hybrid. Two answers improved and three regressed. Measured median lookup rose from 428 to 623 ms. Replaying stored decisions with freshly encoded queries took 400 ms. Test proposed thresholds on a separate split before using them in a project.

When running a paired replay, reuse responses only for the same model, complete question and ordered evidence under identical instructions. Report the number of distinct calls and incremental USD separately from the estimated full cost of each method.

## Read a result correctly

- **Hit@k** means at least one labeled passage appears within the first k delivered bodies. A hidden or oversized body is absent until read. A question requiring multiple sources needs a separate complete-support metric.
- **Wire tokens** count the JSON that the caller receives, including IDs, punctuation and pagination. The public measurements use the Qwen tokenizer. The CLI’s default budget is measured in bytes.
- **Generation tokens** include the model’s input, cache reads, cache writes and output. Reasoning tokens are already included in output when reported that way. Never add the JSON count to a total that already contains it.
- **Exact match** compares a normalized short answer with accepted references. Character F1 measures overlap. Neither metric verifies that an agent implemented a change correctly.
- **Request time** runs from sending a query to reading its response. A sum of request times can exceed elapsed wall time under concurrency. Include startup, indexing and any required follow-up reads separately.
- **USD** from a provider meter and rate-based estimates are different measurements. Record the provider, dates and what is excluded. Reusing a prior answer or cached judgment incurs no new generation charge.

## Reproduce the stages

Build a release binary from the revision under study. Keep a second binary and use independent copies of the same SQLite catalog for paired comparisons. Run time-sensitive comparisons in the same environment and rotate which binary runs first.

```sh
cargo build --release --locked
python bench/paired_reuse.py --help
python bench/paired_links.py --help
python bench/paired_scale.py --help
python bench/paired_answers.py --help
```

The [benchmark directory](https://github.com/BAEM1N/okctx/tree/main/bench) lists fixture preparation, Python dependencies, optional inference commands and aggregate CSVs. Keep private corpora, credentials, SQLite files and model outputs outside version control. Enable network access only for approved inputs.

## Separate connection overhead from model latency

A stream of 40 questions used one connection instead of 82 when embeddings and judgments shared a gateway. It still sent 82 requests. This loopback fixture returns fixed responses. It cannot measure live inference latency, price or accuracy. [Transport experiment and controls](https://github.com/BAEM1N/okctx/blob/main/bench/REPRODUCE.md)

## Separate navigation from retrieval

Tree measurements (`bench/results/tree-summary.csv`) use a fixed 512-byte budget. Compare the first response separately from subsequent reads. A `tree` result can provide a useful next step. Never count an ancestor folder as a document hit. Compare an empty search followed by a folder request with `--tree-on-miss` only when both workflows would actually open that folder.

## Test an agent integration

Freeze the task, initial files, workflow, model, tool permissions, approval rules and stop conditions. Run once without instructions and once with the [project hook](Agents.md). Swap order in the next repetition. Start each trial from a fresh workspace.

Record whether the agent actually invoked okctx, received an empty list, opened a body or chose another tool. Keep all assigned trials in the main comparison. Report completion, functional checks and approval waits separately. Compare elapsed time and total tokens again for pairs in which both solutions passed. A correct file left after a timeout is useful evidence but the run still hit its limit.

Reviewers should score the deliverables outside the agent’s workspace. Withhold tests and reference answers. Publish only shareable aggregates.

[Context budgets](Context.md) · [Evidence checks](Decision.md) · [Ordinary Markdown](Markdown.md)
