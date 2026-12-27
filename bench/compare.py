from encoder import Encoder, np, time, sys, Path, json
from time import perf_counter as now
data = [row.split("|") for row in Path(__file__).with_name("cases.txt").read_text(encoding="utf8").splitlines()]
for model in sys.argv[2:]:
    start = now()
    enc = Encoder(sys.argv[1], model)
    print(model, "load_ms", round(1000*(now()-start)),flush=True)
    start = now()
    docs = np.stack([enc.encode(d,t) for t,d,*_ in data])
    print("docs_ms", round(1000*(now()-start)),docs.shape,flush=True)
    times, queries = [], []
    for col in (2,3):
        for row in data:
            start = now()
            queries.append(enc.encode(row[col]))
            times.append((now()-start)*1000)
    print("query_ms p50 p95", np.percentile(times,[50,95]),flush=True)
    scores = np.stack(queries) @ docs.T
    np.save(Path(sys.argv[1])/(model+"-scores.npy"),scores)
    rank = (-scores).argsort(axis=1).argsort(axis=1)[np.arange(len(scores)),np.arange(len(scores))%len(docs)]+1
    for r in [*np.split(rank,2), rank]:
        print("top1 top3 mrr", sum(r==1),sum(r<=3),round(np.mean(1/r),3),flush=True)
    del enc
