"""Explicit online checks using only public, synthetic queries and a configured Jev gateway."""
import json, os, subprocess, sys, tempfile, statistics
from pathlib import Path
exe = Path(sys.argv[1]).resolve()
if not all(os.getenv(k) for k in ("LITELLM_BASE_URL","LITELLM_API_KEY")):
    sys.exit("Set LITELLM_BASE_URL and LITELLM_API_KEY for live checks")
(Path(__file__).resolve().parent.parent / "target").mkdir(exist_ok=True)
cases = [
    "git merge", "HTTP 404", "Dockerfile",
    "새 버전이 제대로 돌아가는지 어떻게 알아?",
    "실수로 지운 자료를 되살리고 싶어요",
    "출장 때 기차표랑 호텔값을 돌려받으려면?",
    "Git rebase와 merge의 차이점과 각각의 적용 조건을 비교해 줘",
    "PostgreSQL 16에서 장애 전후의 백업 정책과 복구 절차를 비교해 줘"
]
def run(*args):
    p = subprocess.run([exe,*args],env=env,capture_output=True,encoding="utf8",check=True)
    return json.loads(p.stdout),p.stderr
with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parent.parent/"target") as folder:
    root=Path(folder)
    env={**os.environ,"OKCTX_CACHE":str(root/"cache"),"OKCTX_CONFIG":str(root/"settings.json"),
         "OKCTX_PROJECT":str(root/"okf"),"OKCTX_GLOBAL":str(root/"none")}
    (root/"okf").mkdir()
    for i,row in enumerate(Path(__file__).with_name("cases.txt").read_text(encoding="utf8").splitlines()):
        title,desc,*_=row.split("|")
        (root/"okf"/f"{i}.md").write_text(f"---\ntype: Reference\ntitle: {title}\ndescription: {desc}\n---\n",encoding="utf8")
    cfg,_=run("config","--decision","jev","--decision-timeout-ms","10000")
    assert cfg["routing"]["provider"]=="jev"
    lat=[]
    for i,q in enumerate(cases):
        p,_=run("decide",q,"--refresh")
        print(i,p,flush=True)
        assert p["source"]=="live",p
        lat.append(p["elapsed_ms"])
        hit,_=run("decide",q)
        assert hit["source"]=="cache" and hit["answer"]==p["answer"]
    print("p50 ms",statistics.median(lat),"max",max(lat),flush=True)
    # Test actual Jev + search on a fresh public keyword.
    items,log=run("search","Git","--compact","--explain","--decision-threshold","1")
    plan=json.loads(log.splitlines()[0])
    assert plan["source"]=="live" and items and items[0][0]=="project:19.md",(plan,items)
    print("live search",plan,items[0],flush=True)
    same,log=run("search","Git","--compact","--explain","--decision-threshold","1")
    assert same==items and json.loads(log.splitlines()[0])["source"]=="cache"
    fallback,log=run("search","Git","--refresh","--compact","--explain","--decision-timeout-ms","1")
    assert json.loads(log.splitlines()[0])["source"]=="fallback" and fallback==items,log
    print("fallback",log.splitlines()[0],flush=True)
    for bypass in [("--mode","bm25"),("--decision","off")]:
        result,log=run("search","Git","--compact","--explain",*bypass)
        assert result==items and "provider" not in log
    print("cache, timeout, manual mode and off passed",flush=True)
