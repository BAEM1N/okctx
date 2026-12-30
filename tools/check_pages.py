"""Check canonical URLs, translations, local files, headings and rich metadata."""
import json
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree

root = Path(sys.argv[1]).resolve()
urls = set()
langs = {}
class Page(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.path, self.lang, self.canonical = path, None, None
        self.links, self.anchors, self.ids = {}, set(), set()
        self.desc, self.data, self.json_mode = None, None, False
        self.count = 0
        self.crumb, self.in_crumb = '', False
        self.feed(path.read_text(encoding="utf8"))
        self.close()
        assert self.crumb.strip() in {"Getting started","Guides","Reference","시작하기","사용 가이드","참조"}, path
        assert self.desc and self.count == 1 and self.lang in ("en","ko"), path
        assert self.data["url"] == self.canonical == self.links[self.lang], path
        assert self.links["x-default"] == self.links["en"], path
        assert self.data["inLanguage"] == self.lang and self.data["description"] == self.desc, path
        assert self.anchors <= self.ids, (path, self.anchors-self.ids)
        assert self.canonical not in urls, self.canonical
        urls.add(self.canonical)
        langs[self.canonical] = self.links

    def handle_starttag(self, tag, attrs):
        attr = dict(attrs)
        if tag=="div" and attr.get("class")=="crumb":
            self.in_crumb=True
        elif self.in_crumb:
            self.in_crumb=False
        if tag=="html":
            self.lang=attr["lang"]
        if tag=="h1":
            self.count+=1
        if 'id' in attr:
            self.ids.add(attr['id'])
        if tag=="meta" and attr.get("name")=="description":
            self.desc=attr["content"]
        if tag=="script" and attr.get("type")=="application/ld+json":
            self.json_mode=True
        if tag=="link" and attr.get("rel")=="canonical":
            self.canonical=attr["href"]
        if "hreflang" in attr and tag=="link":
            self.links[attr["hreflang"]]=attr["href"]
        link=attr.get("href") or attr.get("src")
        if link and not urlsplit(link).scheme:
            if link.startswith("#"):
                self.anchors.add(unquote(link[1:]))
            else:
                dest=(self.path.parent / unquote(urlsplit(link).path)).resolve()
                assert dest.is_relative_to(root) and dest.is_file(),(self.path,link)

    def handle_data(self, data):
        if self.in_crumb:
            self.crumb+=data
        if self.json_mode:
            self.data=json.loads(data)
            self.json_mode=False

for p in root.rglob("*.html"):
    Page(p)
for links in langs.values():
    assert all(langs[links[l]]==links for l in ("en","ko"))
docs = Path(__file__).resolve().parents[1] / "docs"
sources = {p.stem for p in docs.glob("*.md")}
english = {name for name in sources if not name.endswith("-KO")}
assert {"index", "Markdown", "Integrations", "Benchmarks"} <= english
assert sources == english | {name+"-KO" for name in english}
assert len(urls) == len(sources)
for folder in [root, root/"ko"]:
    entries=json.loads((folder/"search.js").read_text(encoding="utf8").removeprefix("const entries=").removesuffix(";"))
    targets={urlsplit(entry[1]).path.rsplit("/",1)[-1] for entry in entries}
    assert targets == {p.name for p in folder.glob("*.html")},folder
assert urls=={el.text for el in ElementTree.parse(root/"sitemap.xml").iterfind(".//{*}loc")}
assert all(u in (root/"llms.txt").read_text(encoding="utf8") for u in urls)
print("Validated",len(urls),"localized documents")
