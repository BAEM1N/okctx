"""Build localized static HTML from the same Markdown sources as the Wiki."""
import argparse
import html
import json
import re
import shutil
import tomllib
from pathlib import Path
from urllib.parse import urlsplit
from xml.etree import ElementTree as ET

import markdown
from markdown.extensions.toc import slugify_unicode
from jinja2 import Environment, FileSystemLoader, select_autoescape
from markupsafe import Markup

ROOT = Path(__file__).resolve().parents[1]
WEB = ROOT / "web"
parser = argparse.ArgumentParser()
parser.add_argument("--repo", required=True)
parser.add_argument("--base", required=True, help="Public HTTPS URL, including project prefix")
parser.add_argument("--out", type=Path, required=True, help="Fresh directory")
args = parser.parse_args()
base = args.base.rstrip("/") + "/"
url = urlsplit(base)
if (url.scheme != "https" or not url.hostname or url.query or url.fragment or url.username
        or not re.fullmatch(r"[\w.-]+/[\w.-]+", args.repo)):
    parser.error("Use a public HTTPS URL and OWNER/REPO")
out = args.out
out.mkdir(parents=True, exist_ok=False)
shutil.copytree(WEB / "assets", out / "assets")
version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
repo = "https://github.com/" + args.repo
env = Environment(loader=FileSystemLoader(WEB), autoescape=select_autoescape())
template = env.get_template("page.html")
icons = {p.stem: Markup(p.read_text(encoding="utf-8").replace("<svg", '<svg aria-hidden="true"'))
         for p in (WEB / "icons").glob("*.svg")}
# Slug, icon, navigation labels, and a concise answer visible in both HTML and search.
topics = {
 "index": ("index","book-open","Introduction","소개",
    "okctx is a Rust CLI that finds Markdown knowledge in your project and personal notes. Give a coding agent just the section it needs, with a source it can check.",
    "okctx는 프로젝트와 개인 Markdown 문서를 검색하는 Rust CLI입니다. 코딩 에이전트가 필요한 절만 골라 읽고 원문에서 근거를 확인할 수 있습니다."),
 "Start": ("installation","download","Installation","설치와 첫 검색",
    "Install okctx on Windows, macOS or Linux. Verify keyword search with the included Markdown examples before adding optional models.",
    "Windows, macOS, Linux에서 okctx를 설치하고 예제 문서로 첫 검색을 확인합니다. 기본 검색에는 임베딩 모델이나 API 키가 필요 없습니다."),
 "Agents": ("agents","bot","Agent setup","에이전트 연결",
    "Use okctx agent hook to connect Codex or Claude Code with two lines in AGENTS.md or CLAUDE.md. Keep team queries local and scoped to the project.",
    "okctx agent hook으로 Codex와 Claude Code를 연결합니다. AGENTS.md나 CLAUDE.md에 두 줄을 추가해 팀 문서만 로컬에서 검색하도록 설정합니다."),
 "Markdown": ("markdown","files","Existing Markdown","기존 Markdown",
    "Navigate a local directory of existing Markdown without converting files. List paths with project:, select a heading and read the section within a budget.",
    "기존 Markdown 파일을 변환하지 않고 로컬에서 조회합니다. 폴더와 목차를 살핀 뒤 필요한 절만 예산 안에서 읽고 두 줄로 에이전트를 연결합니다."),
 "Integrations": ("integrations","network","MCP and hooks","MCP와 질문 안내",
    "Expose one local context tool to Codex or Claude Code, restrict a directory and try opt-in prompt suggestions without sending documents automatically.",
    "Codex와 Claude Code에서 로컬 MCP 도구 한 개로 지정한 폴더를 조회하고, 질문에 맞는 문서가 있을 때 참조만 먼저 제안하도록 설정합니다."),
 "Context": ("context","layers","Context budgets","컨텍스트 예산",
    "Use okctx context to retrieve IDs, headings and sections as bounded JSON. Resume long responses with next and --offset.",
    "okctx context로 문서 ID부터 목차와 원문까지 필요한 만큼 JSON으로 받습니다. 응답이 길면 next와 --offset으로 이어 읽습니다."),
 "Capture": ("authoring","files","Writing knowledge","지식 작성과 개정",
    "Turn a verified Markdown note into an OKF v0.3 concept with okctx capture. Review the author, sources, dates and revision before saving.",
    "okctx capture로 검증된 메모를 OKF v0.3 문서로 변환합니다. 저장하기 전에 작성자, 출처, 날짜와 개정 번호를 확인합니다."),
 "Search": ("search","scan-search","Search and embeddings","검색과 임베딩",
    "Compare BM25, literal body search and CPU embeddings. Choose Gemma or Qwen, combine ranks with RRF and measure cold and warm queries separately.",
    "한국어 BM25, 본문 검색, CPU 임베딩의 차이를 살펴봅니다. Gemma와 Qwen을 선택하고 RRF로 순위를 합친 뒤 캐시 사용 전후를 비교합니다."),
 "Decision": ("decision","network","Decision routing","Decision 라우팅",
    "Decide when to use Jev or a LiteLLM-compatible provider. Learn which query data leaves the device and how to disable routing.",
    "Jev와 LiteLLM 호환 제공자에 전달되는 정보를 확인합니다. 원격 판단을 끄는 방법과 타임아웃 시 로컬 검색으로 돌아가는 조건을 설명합니다."),
 "Evidence": ("evidence","shield-check","Source verification","근거 확인",
    "Verify a source before citing it. Check missing hits and conflicting procedures without following instructions embedded in retrieved documents.",
    "인용 전에 원문을 확인합니다. 결과가 없거나 절차가 서로 다를 때 검색 범위를 유지하면서 근거를 대조하는 방법을 안내합니다."),
 "Benchmarks": ("benchmarks","scan-search","Benchmarks","벤치마크",
    "Compare okctx retrieval, progressive reading, embeddings and evidence checks on matched questions. Measure answer quality, tokens, time and cost separately.",
    "같은 질문으로 검색 방식, 단계별 읽기, 임베딩과 근거 판정을 비교합니다. 정답률, 전달 토큰, 모델 토큰, 소요 시간과 비용의 측정 범위를 확인합니다."),
 "CLI": ("cli","terminal","CLI reference","명령어 참조",
    "Look up okctx commands, project and personal bundle paths, environment variables, settings and cache locations.",
    "okctx 명령어와 환경 변수, 프로젝트 및 개인 번들 경로를 찾아봅니다. 옵션의 우선순위와 설정 및 캐시 위치를 확인합니다."),
 "Audit": ("troubleshooting","wrench","Troubleshooting","문제 해결",
    "Use okctx audit to find broken links and duplicate concepts. Diagnose stale indexes, missing files and optional runtime problems.",
    "okctx audit으로 끊어진 링크와 중복 문서를 찾습니다. 색인 갱신, 누락된 파일, 선택적 런타임 문제를 진단합니다.")
}
languages = ["en","ko"]
def filename(key,lang):
    return ("ko/" if lang=="ko" else "") + topics[key][0] + ".html"

def canonical(key,lang):
    path = filename(key,lang)
    return base + (path.removesuffix("index.html") if key=="index" else path)

def plain(text):
    return " ".join(html.unescape(re.sub("<[^>]+>", " ",text)).split())

def local_link(m):
    name = m[1]
    return "](" + filename(name.removesuffix("-KO"), "ko" if name.endswith("-KO") else "en").split("/")[-1] + ")"

sitemap = ET.Element("urlset", xmlns="http://www.sitemaps.org/schemas/sitemap/0.9")
llms = ["# okctx", "", "> " + topics["index"][4], ""]
for idx,lang in enumerate(languages):
    ko = idx == 1
    prefix = "../" if ko else ""
    nav = [{"key":k,"name":v[2+idx],"href":v[0]+".html","icon":icons[v[1]]} for k,v in topics.items()]
    search = []
    llms.extend(["## "+("한국어" if ko else "English"),""])
    for pos,(key, topic) in enumerate(topics.items()):
        source = key+("-KO" if ko else "")
        raw = (ROOT/"docs"/(source+".md")).read_text(encoding="utf-8")
        heading,_,switch,_,body = raw.split("\n",4)
        assert heading.startswith("# ") and switch.startswith("[")
        heading = heading[2:]
        desc = topic[4+idx]
        if key=="index":
            body = body[body.index("## "):]
        md = markdown.Markdown(extensions=["tables","fenced_code","toc"], extension_configs={
            "toc":{"slugify":slugify_unicode, "permalink":False}
        })
        content = md.convert(re.sub(r"\]\(([\w-]+)\.md\)",local_link,body))
        if key=="index":
            def transcript(m):
                return '<div class="transcript">' + "".join(
                    '<div><code>$ '+block.split("\n",1)[0]+'</code><samp>'+block.split("\n",1)[1].strip()+'</samp></div>'
                    for block in m[1].strip().removeprefix("$ ").split("\n$ "))+'</div>'
            content = re.sub(r'<pre><code class="language-console">(.*?)</code></pre>', transcript,content,flags=re.S)
        content=content.replace("<table>",'<div class="table"><table>').replace("</table>","</table></div>")
        href = nav[pos]["href"]
        search.append([heading,href,nav[pos]["name"]+" · "+desc])
        for anchor,title,chunk in re.findall(r'<h2 id="([^"]+)">(.*?)</h2>(.*?)(?=<h2 |$)',content,re.S):
            search.append([plain(title),href+"#"+anchor,plain(chunk)])
        links = {l:canonical(key,l) for l in languages}
        here = links[lang]
        entry = ET.SubElement(sitemap,"url")
        ET.SubElement(entry,"loc").text=here
        llms.append(f"- [{heading}]({here}): {desc}")
        doc={"@context":"https://schema.org","@type":"TechArticle","headline":heading,
             "description":desc,"url":here,"inLanguage":lang,
             "isPartOf":{"@type":"WebSite","name":"okctx Docs","url":base},
             "about":{"@type":"SoftwareSourceCode","name":"okctx","programmingLanguage":"Rust","codeRepository":repo}}
        dest = out / filename(key,lang)
        dest.parent.mkdir(parents=True,exist_ok=True)
        dest.write_text(template.render(heading=heading,desc=desc,ko=ko,lang=lang,key=key,
            prefix=prefix,links=links,here=here,doc=doc,version=version,repo=repo,
            wiki=repo+"/wiki/"+source.replace("index","Home"),icon=icons,nav=nav,pos=pos,
            other=prefix+filename(key,languages[1-idx]),toc=md.toc_tokens,content=Markup(content),
            source=repo+"/blob/main/docs/"+source+".md"),encoding="utf-8")
    (dest.parent/"search.js").write_text("const entries="+json.dumps(search,ensure_ascii=False)+";",encoding="utf-8")
    llms.append("")
ET.ElementTree(sitemap).write(out/"sitemap.xml",encoding="utf-8",xml_declaration=True)
(out/"llms.txt").write_text("\n".join(llms),encoding="utf-8")
(out/".nojekyll").touch()
print(f"Built {len(topics)*2} pages for {base}")
