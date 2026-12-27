"""Isolated, keyword-only comparison. Run with Python containing okf-tools and numpy."""
import argparse, os, re, statistics, subprocess, tempfile, time
from pathlib import Path
import numpy as np
from okf_tools.search import VectorIndex

p=argparse.ArgumentParser()
p.add_argument("okctx", type=Path)
p.add_argument("qmd", type=Path, help="path to @tobilu/qmd/bin/qmd")
p.add_argument("--count",type=int,default=20)
args=p.parse_args()
data=[row.split("|") for row in Path(__file__).with_name("cases.txt").read_text(encoding="utf8").splitlines()][:args.count]
binary=args.okctx.resolve()
qmd=["node",args.qmd.resolve()]
okf=Path(__import__("sys").executable).with_name("okf.exe" if os.name=="nt" else "okf")
def run(*args):
    start=time.perf_counter()
    cp=subprocess.run(args,env=env,cwd=docs,capture_output=True)
    if cp.returncode and not (args[0]=="rg" and cp.returncode==1):
        raise RuntimeError(cp.stderr.decode("utf8","replace")[-1000:])
    return (time.perf_counter()-start)*1000,cp.stdout.decode("utf8")
work=Path(__file__).resolve().parent.parent/"target"
work.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=work) as tmp:
    root=Path(tmp)
    docs=root/"docs"
    docs.mkdir()
    env=dict(os.environ,OKCTX_PROJECT=str(docs),OKCTX_CONFIG=str(root/"config"),OKCTX_CACHE=str(root/"cache"),
             INDEX_PATH=str(root/"index.sqlite"),QMD_CONFIG_DIR=str(root/"qmd"),PYTHONUTF8="1")
    (docs/".okf/index").mkdir(parents=True)
    (docs/".okf/config.json").write_text("{}")
    idx=VectorIndex(docs/".okf/index/okf.db")
    for i,(title,desc,*_) in enumerate(data):
        name=f"doc{i:02d}"
        (docs/(name+".md")).write_text(f"---\ntype: Reference\ntitle: {title}\ndescription: {desc}\n---\n# {title}\n\n{desc}\n",encoding="utf8")
        # FTS5 only. VectorIndex requires an unused 384-dimensional slot.
        idx.upsert(name,np.zeros(384,dtype=np.float32),dict(title=title,type="Reference",snippet=desc,mtime=0))
    idx.close()
    run(*qmd,"collection","add",docs,"--name","bench")
    for tool,cmd in {
        "okctx":lambda q:[binary,"context",q,"--scope","project","--mode","bm25","--limit","3"],
        "ripgrep":lambda q:["rg","--no-config","-ilF","--sort","path","-g","*.md","-e",q,"."],
        "okf-tools":lambda q:[okf,"fetch",q,"--mode","keyword","--top-n","3","--format","json"],
        "QMD":lambda q:[*qmd,"search",q,"-n","3","--json"]
    }.items():
        _,sample=run(*cmd(data[0][0]))
        if "doc00" not in sample: raise RuntimeError(f"{tool} probe failed: {sample[:300]}")
        for group,col in [("title",0),("short",3)]:
            times,top1,top3=[],0,0
            for i,row in enumerate(data):
                ms,out=run(*cmd(row[col]))
                ids=list(dict.fromkeys(map(int,re.findall(r"doc(\d+)",out))))
                times.append(ms)
                top1+=int(i in ids[:1])
                top3+=int(i in ids[:3])
            print(tool,group,len(times),top1,top3,round(statistics.median(times),1),flush=True)
